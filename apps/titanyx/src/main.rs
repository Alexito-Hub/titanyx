//! Proceso launcher. Nunca carga un núcleo: solo UI, catálogo, escáner,
//! instalaciones y scraper.
//! Hilos: UI (egui), `library-scan`, `installs` y `background` (red del scraper).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod compat;
mod controls;
mod covers;
mod firmware;
mod installs;
mod migrate;
mod nav;
mod plugins;
mod scanner;
mod sdl_runtime;
mod settings;
mod thumbnails;
mod ui;
mod updater;
mod vault;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use compat::CompatService;
use controls::Controls;
use eframe::egui;
use titanyx_installer::Package;
use titanyx_ipc::{FromRunner, ToRunner};
use titanyx_launcher::arcade::{ArcadeAudit, ArcadeDatIndex, ArcadeEngine};
use titanyx_launcher::{
    GameSession, LaunchError, LaunchOptions, Paths, SessionEvent, System, ps2, ps3, ps4,
};
use titanyx_library::{Catalog, GameEntry};

use installs::{InstallState, Installs};
use nav::{GamepadNav, Nav};
use plugins::PluginService;
use scanner::ScanEvent;
use settings::{HardwareProfile, Settings};
use thumbnails::{RemoteThumbCache, ThumbnailCache};
use titanyx_plugins::PluginKind;
use titanyx_plugins::local::{InstalledLocalPlugin, LocalSourceInput, LocalStore, is_archive_path};
use titanyx_plugins::store::{InstalledPlugin, Store};
use ui::controls::ControlsView;
use ui::playing::PlayingState;
use ui::settings::{SettingsTab, SettingsView};
use ui::titlebar::{PlayingTitlebar, TitlebarAction};
use updater::{UpdateState, Updater};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Filas que se piden a SQLite por página; la UI solo dibuja las visibles.
const PAGE_SIZE: u32 = 500;

fn main() -> anyhow::Result<()> {
    // SDL3.dll va embebida: se prepara antes de cualquier llamada a SDL.
    sdl_runtime::prepare();
    // Un solo ejecutable: cada partida libretro es este mismo .exe relanzado
    // con `--runner` (proceso aparte, como antes).
    let mut cli = std::env::args().skip(1);
    if cli.next().as_deref() == Some("--runner") {
        std::process::exit(titanyx_runner::entry(cli.next()));
    }

    // `RUST_LOG=titanyx=debug` para depurar; por defecto, solo `info`.
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    // Migra los datos del nombre anterior (Auralix) si hace falta.
    let data = migrate::resolve_data_dir()?;
    std::fs::create_dir_all(&data)?;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--import-system-files"))
    {
        let source = std::env::args_os().nth(2).map(PathBuf::from);
        firmware::import(&data, source.as_deref());
        return Ok(());
    }

    let catalog_path = data.join("library.sqlite");
    let catalog = Catalog::open(&catalog_path)?;
    let _ = catalog.reset_inherited_boxart();
    let _ = catalog.reset_missing_boxart();
    let local_store = LocalStore::new(data.join("local-plugins"));
    let current_version: semver::Version = env!("CARGO_PKG_VERSION").parse()?;
    // `--add-folder <ruta>` / `--remove-folder <ruta>` / `--install-local-plugin <ruta>` /
    // `--remove-local-plugin <id>`: gestionan carpetas o plugins locales sin pasar por la UI.
    let mut args = std::env::args().skip(1);
    let mut cli_plugin_action = false;
    let mut open_installed_notice: Option<String> = None;
    while let Some(arg) = args.next() {
        if arg == "--add-folder" || arg == "--remove-folder" {
            let folder = PathBuf::from(
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("{arg} necesita una ruta"))?,
            );
            let folder = std::fs::canonicalize(&folder)
                .map(strip_verbatim)
                .unwrap_or(folder);
            if arg == "--add-folder" {
                catalog.add_folder(&folder)?;
            } else {
                catalog.remove_folder(&folder)?;
            }
        } else if arg == "--install-local-plugin" {
            let path = PathBuf::from(
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("{arg} necesita una ruta"))?,
            );
            let installed = local_store.install_from_path(&path, &current_version)?;
            println!(
                "Plugin local instalado: {} ({})",
                installed.manifest.name, installed.manifest.id
            );
            cli_plugin_action = true;
        } else if arg == "--remove-local-plugin" {
            let id = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("{arg} necesita un id"))?;
            local_store.remove(&id)?;
            println!("Plugin local eliminado: {id}");
            cli_plugin_action = true;
        } else {
            // Doble clic en un `.titanyx-plugin` o `.auralix-plugin` (asociación de Windows): instalar y abrir Plugins.
            let candidate = PathBuf::from(&arg);
            if candidate.is_file() && is_archive_path(&candidate) {
                match local_store.install_from_path(&candidate, &current_version) {
                    Ok(installed) => {
                        open_installed_notice = Some(format!(
                            "Plugin local instalado: {}",
                            installed.manifest.name
                        ));
                    }
                    Err(error) => {
                        open_installed_notice =
                            Some(format!("No se pudo instalar el plugin: {error}"));
                    }
                }
            }
        }
    }
    if cli_plugin_action {
        return Ok(());
    }
    let media_dir = data.join("media");

    let paths = Paths {
        // El runner es este mismo ejecutable en modo `--runner`.
        runner_exe: std::env::current_exe()?,
        cores_dir: data.join("cores"),
        emulators_dir: data.join("emulators"),
        system_dir: data.join("system"),
        saves_dir: data.join("saves"),
    };

    let settings_path = data.join("settings.toml");
    let settings = Settings::load(&settings_path);
    if !settings_path.is_file() {
        settings.save();
    }
    let controls = Controls::load(&data.join("controls.toml"));
    let plugin_store = Store::new(data.join("plugins"));
    let homebrew_root = data.join("homebrew");
    let vault_dir = data.join("games");
    std::fs::create_dir_all(&vault_dir)?;
    let vault_dir = std::fs::canonicalize(&vault_dir)
        .map(strip_verbatim)
        .unwrap_or(vault_dir);
    let _ = vault::cleanup_orphan_bin_duplicates(&vault_dir);
    catalog.add_folder(&vault_dir)?;

    // Migrar descargas antiguas (`homebrew/` o `local-plugins/*/downloads`) a la bóveda interna
    // y quitar esas rutas temporales del catálogo para que ningún borrado externo afecte los juegos.
    let mut legacy_dirs = Vec::new();
    if homebrew_root.exists() {
        legacy_dirs.push(homebrew_root.clone());
    }
    for lp in local_store.list() {
        if let Some(dl) = lp.manifest.runner.download_dir.map(PathBuf::from) {
            if dl.exists() {
                legacy_dirs.push(dl);
            }
        }
    }
    let rpcs3_dir = paths.emulators_dir.join("rpcs3");
    let rpcs3_hdd = ps3::hdd_games_dir(&rpcs3_dir);
    let shadps4_dir = paths.emulators_dir.join("shadPS4");

    // Carpetas externas que versiones anteriores vigilaban (p. ej. Descargas): sus juegos se
    // copian a la bóveda y la carpeta deja de vigilarse, así vaciarla ya no borra nada.
    // `dev_hdd0/game` de RPCS3 sí permanece registrada porque los .pkg PS3 viven ahí.
    let mut external_dirs = Vec::new();
    for folder in catalog.folders().unwrap_or_default() {
        if folder == vault_dir || folder == rpcs3_hdd {
            continue;
        }
        let _ = catalog.remove_folder(&folder);
        if !folder.exists() || legacy_dirs.contains(&folder) {
            continue;
        }
        if folder.starts_with(data.join("local-plugins")) || folder.starts_with(&homebrew_root) {
            legacy_dirs.push(folder);
        } else {
            external_dirs.push(folder);
        }
    }
    if rpcs3_hdd.is_dir() {
        let _ = catalog.add_folder(&rpcs3_hdd);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Titanyx")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([960.0, 600.0])
            // Sin marco del sistema: la barra de título la dibuja Titanyx.
            .with_decorations(false)
            .with_icon(std::sync::Arc::new(window_icon())),
        ..Default::default()
    };
    eframe::run_native(
        "Titanyx",
        options,
        Box::new(move |cc| {
            ui::theme::install_fonts(&cc.egui_ctx);
            ui::theme::apply(&cc.egui_ctx);
            let hardware = HardwareProfile::detect(settings::extract_gpu_name(cc));
            let vault = vault::VaultHandle::spawn(
                vault_dir,
                paths.system_dir.clone(),
                paths.emulators_dir.clone(),
                rpcs3_dir,
                shadps4_dir,
                cc.egui_ctx.clone(),
            )?;
            if !legacy_dirs.is_empty() {
                vault.migrate_legacy(legacy_dirs);
            }
            for folder in external_dirs {
                vault.import_folder(folder, None);
            }
            vault.repair_ps1_sbi();
            let compat = CompatService::spawn(data.join("compat_cache.json"), cc.egui_ctx.clone())?;
            let arcade_dats = Arc::new(Mutex::new(None));
            spawn_reload_arcade_dats(&paths.system_dir, &arcade_dats, &cc.egui_ctx);
            let background = background::spawn(
                catalog_path.clone(),
                media_dir.clone(),
                paths.system_dir.clone(),
                cc.egui_ctx.clone(),
            )?;
            let remote_thumbs =
                RemoteThumbCache::new(media_dir.join("plugin-thumbs"), cc.egui_ctx.clone());
            let scanner = scanner::spawn(catalog_path, cc.egui_ctx.clone())?;
            // Al abrir: detectar juegos nuevos o borrados desde la última vez.
            scanner.scan_all();
            let _ = std::fs::remove_dir_all(updater::temp_installer_cleanup_dir());
            let installs = Installs::spawn(paths.install_dirs(), cc.egui_ctx.clone())?;
            let plugins = PluginService::spawn(
                plugin_store,
                local_store,
                homebrew_root,
                cc.egui_ctx.clone(),
            )?;
            let updater = Updater::spawn(cc.egui_ctx.clone())?;
            let mut app = App {
                plugins,
                vault,
                updater,
                compat,
                arcade_dats,
                arcade_dats_reloaded: false,
                arcade_fallback_queue: Vec::new(),
                arcade_fallback_active: false,
                current_arcade_engine: None,
                settings,
                controls,
                hardware,
                installed_plugins: Vec::new(),
                installed_local_plugins: Vec::new(),
                plugins_view: PluginsView::default(),
                catalog_view: CatalogView::default(),
                local_plugin_view: LocalPluginView::default(),
                library_view: LibraryView::default(),
                settings_view: SettingsView::default(),
                controls_view: ControlsView::default(),
                settings_return_screen: None,
                ctx: cc.egui_ctx.clone(),
                catalog,
                paths,
                background,
                scanner,
                installs,
                gamepad: GamepadNav::new(),
                screen: Screen::Home,
                home: HomeState::default(),
                system_view: SystemView::default(),
                show_library: false,
                scanning: true,
                scan_status: "Actualizando biblioteca…".to_owned(),
                counts: HashMap::new(),
                installed: HashMap::new(),
                games: Vec::new(),
                thumbnails: ThumbnailCache::new(96),
                scenes: ui::scene::Scenes::new(),
                cover_art: covers::CoverArt::new(),
                room_map: None,
                window: egui::Rect::ZERO,
                recent: None,
                remote_thumbs,
                session: None,
                playing: None,
                pending_launch: None,
                pending_restart: None,
                status: String::new(),
            };
            app.refresh();
            app.refresh_installed();
            app.reload_plugins();
            if let Some(notice) = open_installed_notice {
                app.screen = Screen::Plugins;
                app.plugins_view.tab = PluginsTab::Installed;
                app.status = notice;
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

/// Icono de la ventana y de la barra de tareas (logo Monolito, 256 px).
fn window_icon() -> egui::IconData {
    let png = include_bytes!("../../../assets/brand/generated/titanyx-256.png");
    match image::load_from_memory(png) {
        Ok(image) => {
            let rgba = image.to_rgba8();
            egui::IconData {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            }
        }
        Err(error) => {
            tracing::warn!(%error, "icono de ventana no válido");
            egui::IconData::default()
        }
    }
}

/// `canonicalize` en Windows devuelve `\\?\C:\...`; se guarda la forma normal.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    Home,
    /// Garaje: elegir consola.
    Consoles,
    System(System),
    Playing,
    Settings,
    Plugins,
    /// Catálogo homebrew de un plugin instalado (por `id`).
    Catalog(String),
    /// Plugin local privado instalado desde disco (por `id`).
    LocalPlugin(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginsTab {
    #[default]
    Explore,
    Installed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginsFocus {
    Tabs(usize),
    #[default]
    List,
}

#[derive(Debug, Default)]
pub struct PluginsView {
    pub tab: PluginsTab,
    pub selected: usize,
    pub focus: PluginsFocus,
}

#[derive(Debug, Default)]
pub struct CatalogView {
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalPluginFocus {
    Toolbar(usize),
    Systems(usize),
    Languages(usize),
    #[default]
    Results,
}

#[derive(Debug, Default)]
pub struct LocalPluginView {
    pub selected: usize,
    pub query: String,
    pub system: Option<String>,
    pub language: Option<String>,
    pub show_add_source: bool,
    pub source_form: LocalSourceInput,
    /// Si se abrió desde una consola concreta, «Atrás» vuelve a esa consola.
    pub return_to: Option<System>,
    pub focus: LocalPluginFocus,
}

#[derive(Default)]
pub struct HomeState {
    /// Consola elegida en el garaje.
    pub selected: usize,
    /// Objeto elegido en el cuarto.
    pub spot: ui::home::Spot,
    /// La cámara se está acercando a un objeto desde ese instante.
    pub zoom: Option<(ui::home::Spot, f64)>,
    /// Objeto del que habla el cuadro de texto y desde cuándo.
    pub speaking: Option<(ui::home::Spot, f64)>,
    /// Luz de su silueta y su sitio en el decorado.
    pub highlight: Option<(ui::home::Spot, egui::TextureHandle, egui::Rect)>,
}

impl std::fmt::Debug for HomeState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HomeState")
            .field("spot", &self.spot)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemFocus {
    Header(usize),
    #[default]
    Games,
    Actions(usize),
}

#[derive(Debug, Default)]
pub struct SystemView {
    pub selected: usize,
    /// Juego en escena y desde cuándo (animación de entrada).
    pub stage: Option<(Option<i64>, f64)>,
    /// Índice enfocado cuando la lista está vacía (entre cargar y buscar).
    pub empty_selected: usize,
    /// Zona enfocada en la pantalla de consola (cabecera, fila de juegos o barra inferior).
    pub focus: SystemFocus,
    /// Confirmación inline antes de borrar el juego con este `id`.
    pub confirm_delete: Option<i64>,
    /// Caché de estado de guardado `(game_id, has_resume, has_mcd)` para evitar E/S por frame.
    pub save_cache: Option<(i64, bool, bool)>,
    /// Caché de auditoría Arcade `(game_id, preferred_core, audit)` para evitar abrir el `.zip` cada frame.
    pub audit_cache: Option<(i64, Option<String>, ArcadeAudit)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFocus {
    Header(usize),
    Filters(usize),
    List(usize),
}

impl Default for LibraryFocus {
    fn default() -> Self {
        Self::List(0)
    }
}

#[derive(Debug)]
pub struct LibraryView {
    pub query: String,
    pub system_filter: Option<System>,
    pub focus: LibraryFocus,
    pub games: Vec<GameEntry>,
    pub storage_bytes: u64,
    pub dirty: bool,
}

impl Default for LibraryView {
    fn default() -> Self {
        Self {
            query: String::new(),
            system_filter: None,
            focus: LibraryFocus::default(),
            games: Vec::new(),
            storage_bytes: 0,
            dirty: true,
        }
    }
}

pub struct App {
    pub plugins: PluginService,
    pub vault: vault::VaultHandle,
    pub updater: Updater,
    pub compat: CompatService,
    pub arcade_dats: Arc<Mutex<Option<Arc<ArcadeDatIndex>>>>,
    pub arcade_dats_reloaded: bool,
    pub arcade_fallback_queue: Vec<ArcadeEngine>,
    pub arcade_fallback_active: bool,
    pub current_arcade_engine: Option<ArcadeEngine>,
    pub settings: Settings,
    pub controls: Controls,
    pub hardware: HardwareProfile,
    /// Plugins instalados (se releen solo cuando cambian).
    pub installed_plugins: Vec<InstalledPlugin>,
    /// Plugins locales privados instalados por el usuario.
    pub installed_local_plugins: Vec<InstalledLocalPlugin>,
    pub plugins_view: PluginsView,
    pub catalog_view: CatalogView,
    pub local_plugin_view: LocalPluginView,
    pub library_view: LibraryView,
    pub settings_view: SettingsView,
    pub controls_view: ControlsView,
    pub settings_return_screen: Option<Screen>,
    pub ctx: egui::Context,
    pub catalog: Catalog,
    pub paths: Paths,
    pub background: background::Handle,
    pub scanner: scanner::Handle,
    pub installs: Installs,
    pub gamepad: GamepadNav,
    pub screen: Screen,
    pub home: HomeState,
    pub system_view: SystemView,
    pub show_library: bool,
    pub scanning: bool,
    pub scan_status: String,
    pub counts: HashMap<String, u32>,
    /// Caché de "¿está instalado lo que necesita?" (evita tocar el disco cada frame).
    pub installed: HashMap<System, bool>,
    pub games: Vec<GameEntry>,
    pub thumbnails: ThumbnailCache,
    /// Decorados de la interfaz y portada grande del juego elegido.
    pub scenes: ui::scene::Scenes,
    pub cover_art: covers::CoverArt,
    pub room_map: Option<ui::scene::RoomMap>,
    /// Toda la ventana: las escenas pasan por debajo de la barra superior.
    pub window: egui::Rect,
    /// Último juego jugado (el que tiene la partida guardada más reciente).
    pub recent: Option<GameEntry>,
    pub remote_thumbs: RemoteThumbCache,
    pub session: Option<GameSession>,
    pub playing: Option<PlayingState>,
    /// Juego elegido mientras se instalaba su emulador: se abre al terminar.
    pub pending_launch: Option<GameEntry>,
    /// Reinicio al cambiar la resolución 3D en medio de una partida.
    pub pending_restart: Option<(GameEntry, bool)>,
    pub status: String,
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            session.stop();
        }
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("screen", &self.screen)
            .finish_non_exhaustive()
    }
}

impl App {
    /// Relee recuentos y juegos desde SQLite.
    pub fn refresh(&mut self) {
        let result = (|| -> Result<(), titanyx_library::LibraryError> {
            self.counts = self.catalog.count_by_system()?.into_iter().collect();
            if let Screen::System(system) = self.screen {
                self.games = self.catalog.page(system.id(), "", PAGE_SIZE)?;
                self.system_view.selected = self
                    .system_view
                    .selected
                    .min(self.games.len().saturating_sub(1));
                self.system_view.save_cache = None;
                self.system_view.audit_cache = None;
                if let Some(cid) = self.system_view.confirm_delete
                    && !self.games.iter().any(|g| g.id == cid)
                {
                    self.system_view.confirm_delete = None;
                }
            }
            self.library_view.dirty = true;
            let games = self.catalog.query_games(None, "", PAGE_SIZE)?;
            self.recent = games
                .into_iter()
                .filter_map(|game| Some((self.last_played(&game)?, game)))
                .max_by_key(|(played, _)| *played)
                .map(|(_, game)| game);
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
    }

    pub fn refresh_library_view(&mut self) {
        if !self.library_view.dirty {
            return;
        }
        let sys_id = self.library_view.system_filter.map(System::id);
        match self
            .catalog
            .query_games(sys_id, &self.library_view.query, PAGE_SIZE)
        {
            Ok(list) => self.library_view.games = list,
            Err(error) => self.status = error.to_string(),
        }
        self.library_view.storage_bytes = self.catalog.total_storage_bytes().unwrap_or(0);
        self.library_view.dirty = false;
    }

    /// Cuándo se guardó por última vez la partida de un juego.
    fn last_played(&self, game: &GameEntry) -> Option<std::time::SystemTime> {
        let system = System::from_id(&game.system)?;
        let cores: &[&str] = match system {
            System::Arcade => &["fbneo", "mame2003_plus", "mame"],
            _ => &[system.core()],
        };
        let saved = |path: PathBuf| std::fs::metadata(path).ok()?.modified().ok();
        cores
            .iter()
            .flat_map(|core| {
                let saves = titanyx_ipc::GameSavePaths::for_rom(
                    &self.paths.saves_dir.join(core),
                    std::path::Path::new(&game.path),
                );
                [
                    saved(saves.auto_state.clone()),
                    saved(saves.srm.clone()),
                    saved(saves.slot(1)),
                ]
            })
            .flatten()
            .max()
    }

    /// Nombre para enseñar; los arcade se buscan en las listas de FBNeo y MAME.
    pub fn game_title(&self, game: &GameEntry) -> String {
        let dats = self.arcade_dats.lock().unwrap_or_else(|e| e.into_inner());
        titanyx_launcher::arcade::game_title(&game.title, &game.system, dats.as_deref())
    }

    /// Abre la consola de un juego con él ya elegido.
    pub fn show_game(&mut self, game: &GameEntry) {
        let Some(system) = System::from_id(&game.system) else {
            return;
        };
        self.home.selected = System::ALL.iter().position(|&s| s == system).unwrap_or(0);
        self.open_system(system);
        self.system_view.selected = self.games.iter().position(|g| g.id == game.id).unwrap_or(0);
    }

    /// De los juegos de una consola se vuelve al garaje.
    pub fn leave_system(&mut self) {
        self.go_home();
        self.screen = Screen::Consoles;
    }

    pub fn open_library(&mut self) {
        self.library_view.dirty = true;
        self.show_library = true;
    }

    /// Abre un selector de archivos de juegos (ROM, ISO, CHD, CUE, PKG, ZIP…) y los copia a la bóveda interna.
    pub fn import_games_dialog(&mut self, hint: Option<System>) {
        if hint == Some(System::Ps4) {
            let Some(folder) = rfd::FileDialog::new()
                .set_title("Seleccionar carpeta del juego de PS4 (CUSAxxxxx con eboot.bin)")
                .pick_folder()
            else {
                return;
            };
            self.status = "Copiando juego de PS4 a la biblioteca de Titanyx…".to_owned();
            self.vault.import_folder(folder, Some(System::Ps4));
            return;
        }
        let title = match hint {
            Some(sys) => format!("Cargar juego de {} en Titanyx", ui::home::system_title(sys)),
            None => "Cargar juegos en Titanyx (se copiarán a tu biblioteca)".to_owned(),
        };
        let Some(files) = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(
                "Juegos, paquetes y BIOS compatibles",
                &[
                    "iso", "chd", "cue", "pbp", "rvz", "wia", "wbfs", "wad", "gcz", "ciso", "gcm",
                    "sfc", "smc", "fig", "swc", "gba", "nes", "fds", "unf", "unif", "zip", "7z",
                    "bin", "img", "pkg", "rap", "pup", "sprx",
                ],
            )
            .pick_files()
        else {
            return;
        };
        self.status = "Copiando juego a la biblioteca de Titanyx…".to_owned();
        self.vault.import_files(files, hint);
    }

    /// Copia todos los juegos detectados en una carpeta externa hacia la bóveda interna de Titanyx.
    pub fn import_folder_dialog(&mut self, hint: Option<System>) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Importar juegos de una carpeta (se guardará una copia en Titanyx)")
            .pick_folder()
        else {
            return;
        };
        self.status = "Copiando juegos a la biblioteca de Titanyx…".to_owned();
        self.vault.import_folder(folder, hint);
    }

    /// Elimina permanentemente un juego de la biblioteca y borra su copia interna en Titanyx.
    pub fn delete_game(&mut self, game: &GameEntry) {
        let rpcs3_hdd = self.rpcs3_hdd_dir();
        match self.catalog.remove_game(game.id) {
            Ok(Some(removed)) => {
                if let Err(err) =
                    vault::delete_game_on_disk_in(&self.vault.root, Some(&rpcs3_hdd), &removed)
                {
                    self.status =
                        format!("Quitado del catálogo, pero no se pudo borrar el archivo: {err}");
                } else {
                    let name = titanyx_launcher::detect::clean_display_title(
                        &removed.title,
                        &removed.system,
                    );
                    self.status = format!("Juego eliminado: {name}");
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.status = error.to_string();
            }
        }
        self.system_view.confirm_delete = None;
        self.system_view.audit_cache = None;
        self.thumbnails.clear();
        self.refresh();
    }

    pub fn refresh_installed(&mut self) {
        let dirs = self.paths.install_dirs();
        self.installed = System::ALL
            .iter()
            .map(|&s| (s, dirs.installed(s.package()).is_some()))
            .collect();
    }

    pub fn count(&self, system: System) -> u32 {
        self.counts.get(system.id()).copied().unwrap_or(0)
    }

    pub fn total_games(&self) -> u32 {
        self.counts.values().sum()
    }

    pub fn is_installed(&self, system: System) -> bool {
        self.installed.get(&system).copied().unwrap_or(false)
    }

    pub fn open_system(&mut self, system: System) {
        self.screen = Screen::System(system);
        self.system_view = SystemView::default();
        self.thumbnails.clear();
        self.refresh();
        // Al entrar, se instala el motor principal y los paquetes complementarios que falten.
        if !self.is_installed(system) {
            self.installs.request(system.package());
        }
        let dirs = self.paths.install_dirs();
        for &pkg in system.extra_packages() {
            if dirs.installed(pkg).is_none() {
                self.installs.request(pkg);
            }
        }
    }

    /// Abre un plugin local con filtros opcionales de consola/arquitectura.
    pub fn open_local_plugin(&mut self, id: String, for_system: Option<System>) {
        let Some(plugin) = self
            .installed_local_plugins
            .iter()
            .find(|p| p.manifest.id == id)
            .cloned()
        else {
            return;
        };
        let sys_filter = for_system.map(|s| s.id().to_owned());
        self.local_plugin_view = LocalPluginView {
            system: sys_filter.clone(),
            return_to: for_system,
            ..Default::default()
        };
        self.plugins.discover_local(plugin, None, sys_filter, None);
        self.screen = Screen::LocalPlugin(id);
    }

    /// Relee los plugins instalados y reaplica el tema activo (o el de serie
    /// si el plugin desapareció, por ejemplo porque el registro lo retiró).
    pub fn reload_plugins(&mut self) {
        self.installed_plugins = self.plugins.store.list();
        self.installed_local_plugins = self.plugins.local_store.list();
        let theme = self.settings.active_theme.as_deref().and_then(|id| {
            self.installed_plugins
                .iter()
                .find(|p| p.manifest.id == id)
                .and_then(|p| match p.manifest.kind() {
                    Some(PluginKind::Theme(spec)) => Some(spec.clone()),
                    _ => None,
                })
        });
        if theme.is_none() && self.settings.active_theme.take().is_some() {
            self.settings.save();
        }
        ui::theme::set_theme(&self.ctx, theme.as_ref());
    }

    pub fn use_theme(&mut self, id: Option<String>) {
        self.settings.active_theme = id;
        self.settings.save();
        self.reload_plugins();
    }

    pub fn remove_plugin(&mut self, id: &str) {
        match self.plugins.store.remove(id) {
            Ok(()) => self.status = "Plugin quitado".to_owned(),
            Err(error) => self.status = error.to_string(),
        }
        self.reload_plugins();
    }

    pub fn install_local_plugin(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Importar paquete de plugin (.titanyx-plugin, .auralix-plugin, .zip o local-plugin.toml)")
            .add_filter("Paquete de plugin Titanyx", &["titanyx-plugin", "auralix-plugin", "zip", "toml"])
            .pick_file()
        else {
            return;
        };
        self.status = "Extrayendo e importando plugin local…".to_owned();
        self.plugins.install_local_async(path);
    }

    pub fn open_folder(&mut self, dir: &std::path::Path) {
        let _ = std::fs::create_dir_all(dir);
        #[cfg(windows)]
        let res = std::process::Command::new("explorer").arg(dir).spawn();
        #[cfg(target_os = "macos")]
        let res = std::process::Command::new("open").arg(dir).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let res = std::process::Command::new("xdg-open").arg(dir).spawn();
        if let Err(error) = res {
            self.status = format!("No se pudo abrir la carpeta: {error}");
        }
    }

    pub fn remove_local_plugin(&mut self, id: &str) {
        match self.plugins.local_store.remove(id) {
            Ok(()) => self.status = "Plugin local quitado".to_owned(),
            Err(error) => self.status = error.to_string(),
        }
        self.reload_plugins();
    }

    /// Juegos homebrew descargados: se integran en la bóveda interna de Titanyx.
    fn homebrew_downloaded(&mut self) {
        let root = self.plugins.homebrew_root.clone();
        self.vault.migrate_legacy(vec![root]);
    }

    /// Descargas terminadas de un plugin local: moverlas/extraerlas a la bóveda interna.
    fn local_downloads_added(&mut self, items: Vec<(String, PathBuf, Option<String>)>) {
        for (job_key, path, sys_str) in items {
            let hint = sys_str.as_deref().and_then(System::from_id);
            self.vault.ingest_download(path, hint, Some(job_key));
        }
    }

    pub fn go_home(&mut self) {
        self.screen = Screen::Home;
        self.games.clear();
        self.thumbnails.clear();
    }

    pub fn open_settings(&mut self) {
        if self.screen != Screen::Settings {
            self.settings_return_screen = Some(self.screen.clone());
            self.screen = Screen::Settings;
        }
    }

    pub fn go_back_from_settings(&mut self) {
        let prev = self.settings_return_screen.take().unwrap_or(Screen::Home);
        match prev {
            Screen::System(sys) => self.open_system(sys),
            Screen::Playing if self.session.is_some() => self.screen = Screen::Playing,
            other => self.screen = other,
        }
    }

    pub fn toggle_playing_pause(&mut self) {
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        p.paused = !p.paused;
        let paused = p.paused;
        if let Some(session) = &self.session {
            session.send(if paused {
                &ToRunner::Pause
            } else {
                &ToRunner::Resume
            });
        }
    }

    pub fn send_quick_save(&mut self) {
        if let Some(session) = &self.session {
            session.send(&ToRunner::SaveState { slot: 1 });
        }
    }

    pub fn send_quick_load(&mut self) {
        if let Some(session) = &self.session {
            session.send(&ToRunner::LoadState { slot: 1 });
        }
    }

    pub fn toggle_playing_fullscreen(&mut self) {
        let Some(p) = self.playing.as_mut() else {
            return;
        };
        p.fullscreen = !p.fullscreen;
        p.fullscreen_bar_revealed = false;
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(p.fullscreen));
    }

    pub fn exit_active_game(&mut self) {
        let Some(session) = &self.session else {
            self.screen = Screen::Home;
            return;
        };
        if let Some(p) = self.playing.as_mut() {
            p.closing_since = Some(Instant::now());
        }
        session.stop();
    }

    pub fn restart_active_game(&mut self) {
        if let Some(p) = &self.playing {
            self.pending_restart = Some((p.game.clone(), false));
        }
        self.exit_active_game();
    }

    /// Indica si un juego tiene `(estado_para_continuar, memory_card_o_srm_guardada)`.
    pub fn game_save_status(&self, system: System, game: &GameEntry) -> (bool, bool) {
        if system == System::Arcade {
            let candidates: &[&str] = match game.preferred_core.as_deref() {
                Some("fbneo") => &["fbneo"],
                Some("mame2003_plus") => &["mame2003_plus"],
                Some("mame") => &["mame"],
                _ => &["fbneo", "mame2003_plus", "mame"],
            };
            for core in candidates {
                let saves = titanyx_ipc::GameSavePaths::for_rom(
                    &self.paths.saves_dir.join(core),
                    std::path::Path::new(&game.path),
                );
                let has_auto = saves.auto_state.is_file();
                let has_srm = saves.srm.is_file() || saves.slot(1).is_file();
                if has_auto || has_srm {
                    return (has_auto, has_srm);
                }
            }
            return (false, false);
        }
        let saves = titanyx_ipc::GameSavePaths::for_rom(
            &self.paths.saves_dir.join(system.core()),
            std::path::Path::new(&game.path),
        );
        let has_card = match system {
            // Tarjeta de memoria compartida por todos los juegos de PS2.
            System::Ps2 => self
                .paths
                .emulators_dir
                .join("pcsx2")
                .join("memcards")
                .join("Mcd001.ps2")
                .is_file(),
            _ => saves.srm.is_file(),
        };
        (
            saves.auto_state.is_file(),
            has_card || saves.slot(1).is_file(),
        )
    }

    pub fn rpcs3_dir(&self) -> PathBuf {
        self.paths.emulators_dir.join("rpcs3")
    }

    pub fn rpcs3_hdd_dir(&self) -> PathBuf {
        ps3::hdd_games_dir(&self.rpcs3_dir())
    }

    pub fn shadps4_dir(&self) -> PathBuf {
        self.paths.emulators_dir.join("shadPS4")
    }

    pub fn has_ps3_firmware(&self) -> bool {
        ps3::has_firmware(&self.paths.emulators_dir)
    }

    pub fn ps4_sys_modules_status(&self) -> ps4::SysModulesStatus {
        ps4::check_sys_modules(&self.shadps4_dir())
    }

    pub fn arcade_core_installed(&self, engine: ArcadeEngine) -> bool {
        match engine.core_name() {
            Some(core) => self
                .paths
                .install_dirs()
                .installed(Package::LibretroCore(core))
                .is_some(),
            None => true,
        }
    }

    pub fn arcade_dats_loaded(&self) -> bool {
        self.arcade_dats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn install_ps3_firmware(&mut self) {
        self.installs.request(Package::Ps3Firmware);
        self.status = "Descargando firmware oficial de PlayStation 3…".to_owned();
    }

    pub fn install_ps3_pkg_rap_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .set_title("Instalar paquete .pkg, licencia .rap o firmware .pup de PS3")
            .add_filter(
                "Paquetes y licencias PS3",
                &["pkg", "rap", "pup", "PKG", "RAP", "PUP"],
            )
            .pick_files()
        else {
            return;
        };
        // Los paquetes los instala RPCS3 en segundo plano; se descarga solo
        // cuando hace falta.
        let has_package = files
            .iter()
            .any(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg")));
        if has_package
            && self
                .paths
                .install_dirs()
                .installed(Package::Rpcs3)
                .is_none()
        {
            self.installs.request(Package::Rpcs3);
            self.status = "Descargando el instalador de paquetes de PS3… vuelve a cargar el .pkg cuando termine".to_owned();
            return;
        }
        self.status = "Instalando archivos de PlayStation 3…".to_owned();
        self.vault.import_files(files, Some(System::Ps3));
    }

    pub fn install_ps4_modules_dialog(&mut self) {
        let Some(files) = rfd::FileDialog::new()
            .set_title("Seleccionar módulos LLE de PS4 (.sprx o .zip)")
            .add_filter("Módulos LLE PS4", &["sprx", "zip", "SPRX", "ZIP"])
            .pick_files()
        else {
            return;
        };
        match ps4::install_sys_modules(&self.shadps4_dir(), &files) {
            Ok(n) => self.status = format!("{n} módulos PS4 (.sprx) instalados"),
            Err(err) => self.status = format!("No se pudieron instalar los módulos PS4: {err}"),
        }
    }

    pub fn set_game_preferred_core(&mut self, game_id: i64, engine: ArcadeEngine) {
        let core_opt = engine.core_name().map(str::to_owned);
        if let Err(err) = self
            .catalog
            .set_preferred_core(game_id, core_opt.as_deref())
        {
            self.status = format!("No se pudo guardar el motor Arcade: {err}");
            return;
        }
        for g in &mut self.games {
            if g.id == game_id {
                g.preferred_core = core_opt.clone();
            }
        }
        self.system_view.audit_cache = None;
        self.system_view.save_cache = None;
        if let Some(p) = self.playing.as_mut()
            && p.game.id == game_id
        {
            p.game.preferred_core = core_opt;
            p.needs_engine_restart = true;
        }
        self.status = format!("Motor Arcade fijado en {}", engine.label());
    }

    pub fn cached_arcade_audit(&mut self, game: &GameEntry) -> ArcadeAudit {
        if let Some((id, ref pref, ref cached)) = self.system_view.audit_cache
            && id == game.id
            && *pref == game.preferred_core
        {
            return cached.clone();
        }
        let preferred = game
            .preferred_core
            .as_deref()
            .map(ArcadeEngine::from_id)
            .unwrap_or(ArcadeEngine::Auto);
        let guard = self.arcade_dats.lock().unwrap_or_else(|e| e.into_inner());
        let audit = titanyx_launcher::arcade::audit_romset(
            std::path::Path::new(&game.path),
            &self.paths.system_dir,
            guard.as_deref(),
            preferred,
        );
        self.system_view.audit_cache = Some((game.id, game.preferred_core.clone(), audit.clone()));
        audit
    }

    pub fn cached_game_save_status(&mut self, system: System, game: &GameEntry) -> (bool, bool) {
        if let Some((id, a, b)) = self.system_view.save_cache
            && id == game.id
        {
            return (a, b);
        }
        let (a, b) = self.game_save_status(system, game);
        self.system_view.save_cache = Some((game.id, a, b));
        (a, b)
    }

    pub fn launch(&mut self, game: &GameEntry) {
        let resume =
            System::from_id(&game.system).is_some_and(|sys| self.game_save_status(sys, game).0);
        self.launch_mode(game, resume);
    }

    pub fn launch_mode(&mut self, game: &GameEntry, resume_state: bool) {
        if self.session.is_some() {
            return;
        }
        let Some(system) = System::from_id(&game.system) else {
            return;
        };
        let display_name = self.game_title(game);
        if !self.is_installed(system) {
            self.installs.request(system.package());
            self.pending_launch = Some(game.clone());
            self.status = format!(
                "Instalando {}… «{display_name}» se abrirá al terminar",
                system.package().display_name()
            );
            return;
        }

        if system == System::Arcade {
            let preferred = game
                .preferred_core
                .as_deref()
                .map(ArcadeEngine::from_id)
                .unwrap_or(ArcadeEngine::Auto);
            let audit = self.cached_arcade_audit(game);
            if preferred != ArcadeEngine::Auto {
                if !self.arcade_core_installed(preferred) {
                    if let Some(core) = preferred.core_name() {
                        self.installs.request(Package::LibretroCore(core));
                        self.pending_launch = Some(game.clone());
                        self.status = format!(
                            "Instalando núcleo {}… «{display_name}» se abrirá al terminar",
                            preferred.label()
                        );
                        return;
                    }
                }
                self.arcade_fallback_queue.clear();
                self.arcade_fallback_active = false;
                self.launch_with_arcade_engine(game, resume_state, preferred);
                return;
            }

            let mut installed_chain: Vec<ArcadeEngine> = audit
                .fallback_order
                .iter()
                .copied()
                .filter(|&e| self.arcade_core_installed(e))
                .collect();
            if installed_chain.is_empty() {
                installed_chain.push(ArcadeEngine::Fbneo);
            }
            let primary = installed_chain.remove(0);
            self.arcade_fallback_queue = installed_chain;
            self.arcade_fallback_active = false;
            self.launch_with_arcade_engine(game, resume_state, primary);
            return;
        }

        self.arcade_fallback_queue.clear();
        self.arcade_fallback_active = false;
        self.current_arcade_engine = None;

        let options = LaunchOptions {
            resume_state,
            embedded: true,
            auto_save_on_exit: self.settings.auto_save_on_exit,
            volume_pct: self.settings.volume,
            muted: self.settings.muted,
            graphics: self.settings.graphics_prefs(&self.hardware),
            core_override: None,
            core_options: Vec::new(),
            gamepad_maps: self.controls.gamepad_maps(system),
            keyboard_players: self.controls.keyboard_players(system),
            port_device: (system == System::Wii).then(|| self.controls.wii_controller().device()),
        };
        self.launch_with_options_internal(system, game, &display_name, options);
    }

    fn launch_with_arcade_engine(
        &mut self,
        game: &GameEntry,
        resume_state: bool,
        engine: ArcadeEngine,
    ) {
        let display_name = self.game_title(game);
        self.current_arcade_engine = Some(engine);
        let options = LaunchOptions {
            resume_state,
            embedded: true,
            auto_save_on_exit: self.settings.auto_save_on_exit,
            volume_pct: self.settings.volume,
            muted: self.settings.muted,
            graphics: self.settings.graphics_prefs(&self.hardware),
            core_override: engine.core_name().map(str::to_owned),
            core_options: engine.core_options(),
            gamepad_maps: self.controls.gamepad_maps(System::Arcade),
            keyboard_players: self.controls.keyboard_players(System::Arcade),
            port_device: None,
        };
        self.launch_with_options_internal(System::Arcade, game, &display_name, options);
    }

    fn launch_with_options_internal(
        &mut self,
        system: System,
        game: &GameEntry,
        display_name: &str,
        options: LaunchOptions,
    ) {
        let ctx = self.ctx.clone();
        let notify = Arc::new(move || ctx.request_repaint());
        match titanyx_launcher::launch(system, game.path.as_ref(), &self.paths, &options, notify) {
            Ok(session) => {
                // Mientras se juega, el launcher suelta carátulas y pausa el scraper.
                self.thumbnails.clear();
                self.scenes.clear();
                self.cover_art.clear();
                self.background.pause();
                self.gamepad.suspend();
                self.playing = Some(PlayingState::new(
                    game.clone(),
                    system,
                    display_name.to_owned(),
                    self.settings.video_filter,
                    self.controls.game_keyboard(system),
                ));
                self.screen = Screen::Playing;
                self.status = if options.resume_state {
                    format!("Continuando: {display_name}")
                } else {
                    format!("Jugando: {display_name}")
                };
                self.session = Some(session);
            }
            Err(LaunchError::MissingBios(bios_dir)) => self.ask_ps2_bios(&bios_dir, game),
            Err(LaunchError::MissingPs3Firmware) => {
                self.pending_launch = Some(game.clone());
                self.install_ps3_firmware();
                self.status = format!(
                    "Instalando firmware oficial PS3… «{display_name}» se abrirá al terminar"
                );
            }
            Err(error) => self.status = error.to_string(),
        }
    }

    pub fn has_ps2_bios(&self) -> bool {
        ps2::find_bios(&ps2::bios_dir(&self.paths.emulators_dir)).is_some()
    }

    pub fn install_ps2_bios_dialog(&mut self) {
        let bios_dir = ps2::bios_dir(&self.paths.emulators_dir);
        let Some(file) = rfd::FileDialog::new()
            .set_title("Elige tu BIOS de PS2 (.bin, .rom, .zip o .7z)")
            .add_filter(
                "BIOS de PS2",
                &["bin", "rom", "rom0", "zip", "7z", "BIN", "ROM", "ZIP", "7Z"],
            )
            .add_filter("Todos los archivos", &["*"])
            .pick_file()
        else {
            return;
        };
        match ps2::install_bios(&file, &bios_dir) {
            Ok(name) => self.status = format!("BIOS de PS2 ({name}) instalada y lista para jugar"),
            Err(error) => self.status = format!("No se pudo usar esa BIOS: {error}"),
        }
    }

    /// La BIOS de PS2 la aporta el usuario (Titanyx nunca la descarga). Se copia
    /// una vez (acepta `.bin`, `.rom`, `.zip` o `.7z`) y se abre el juego.
    fn ask_ps2_bios(&mut self, bios_dir: &std::path::Path, game: &GameEntry) {
        let Some(file) = rfd::FileDialog::new()
            .set_title("PS2 necesita una BIOS: elige el archivo (.bin, .rom, .zip o .7z)")
            .add_filter(
                "BIOS de PS2",
                &["bin", "rom", "rom0", "zip", "7z", "BIN", "ROM", "ZIP", "7Z"],
            )
            .add_filter("Todos los archivos", &["*"])
            .pick_file()
        else {
            self.status = "PS2 necesita una BIOS (p. ej. SCPH-70012.bin, .rom o .zip). Cárgalo con «+ Cargar BIOS».".to_owned();
            return;
        };
        match ps2::install_bios(&file, bios_dir) {
            Ok(name) => {
                self.status = format!("BIOS de PS2 ({name}) guardada en Titanyx");
                self.launch(game);
            }
            Err(error) => self.status = format!("No se pudo usar esa BIOS: {error}"),
        }
    }

    fn handle_session_events(&mut self) {
        let Some(session) = &self.session else { return };
        let mut finished = false;
        let mut exit_code: Option<i32> = None;
        while let Some(event) = session.try_event() {
            match event {
                SessionEvent::Runner(FromRunner::Started { core, fps }) => {
                    if let Some(p) = self.playing.as_mut() {
                        p.runner_started = true;
                        p.active_core = Some(core.clone());
                        if self.arcade_fallback_active
                            && p.system == System::Arcade
                            && let Some(engine) = self.current_arcade_engine
                            && let Some(core_id) = engine.core_name()
                        {
                            let _ = self.catalog.set_preferred_core(p.game.id, Some(core_id));
                            p.game.preferred_core = Some(core_id.to_owned());
                            for g in &mut self.games {
                                if g.id == p.game.id {
                                    g.preferred_core = Some(core_id.to_owned());
                                }
                            }
                            self.system_view.audit_cache = None;
                        }
                    }
                    self.arcade_fallback_active = false;
                    self.status = format!("Jugando · {core} · {fps:.0} fps");
                }
                SessionEvent::Runner(FromRunner::StateSaved { slot }) => {
                    self.status = format!("Progreso guardado en la ranura {slot}");
                }
                SessionEvent::Runner(FromRunner::StateLoaded { slot }) => {
                    self.status = format!("Progreso cargado desde la ranura {slot}");
                }
                SessionEvent::Runner(FromRunner::Error(error)) => {
                    if let Some(p) = self.playing.as_mut() {
                        p.last_error = Some(error.clone());
                    }
                    self.status = error;
                }
                SessionEvent::Runner(FromRunner::Exited) => {}
                SessionEvent::Exited(status) => {
                    finished = true;
                    exit_code = status.and_then(|s| s.code());
                    self.status = match exit_code {
                        Some(0) | None => "Juego cerrado".to_owned(),
                        Some(code) => self
                            .playing
                            .as_mut()
                            .and_then(|p| p.last_error.take())
                            .unwrap_or_else(|| {
                                format!("La partida se cerró de forma inesperada (código {code})")
                            }),
                    };
                }
            }
        }
        if let Some(p) = &self.playing
            && let Some(since) = p.closing_since
            && since.elapsed() > Duration::from_millis(7000)
        {
            session.force_kill();
        }
        if finished {
            if let Some(p) = &self.playing
                && p.system == System::Arcade
                && !p.runner_started
                && p.closing_since.is_none()
                && p.started_at.elapsed() < Duration::from_secs(5)
                && exit_code.is_some_and(|c| c != 0)
                && !self.arcade_fallback_queue.is_empty()
            {
                let next_engine = self.arcade_fallback_queue.remove(0);
                let game = p.game.clone();
                self.session = None;
                self.playing = None;
                self.arcade_fallback_active = true;
                self.status = format!(
                    "Motor incompatibilidad detectada · Probando {}…",
                    next_engine.label()
                );
                self.launch_with_arcade_engine(&game, false, next_engine);
                return;
            }
            let return_sys = self.playing.as_ref().map(|p| p.system);
            let was_fullscreen = self.playing.as_ref().is_some_and(|p| p.fullscreen);
            self.session = None;
            self.playing = None;
            self.arcade_fallback_queue.clear();
            self.arcade_fallback_active = false;
            self.current_arcade_engine = None;
            if was_fullscreen {
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            self.background.resume();
            self.gamepad.resume();
            if let Some((game, resume)) = self.pending_restart.take() {
                self.launch_mode(&game, resume);
            } else if self.screen == Screen::Playing {
                if let Some(sys) = return_sys {
                    self.open_system(sys);
                } else {
                    self.go_home();
                }
            }
        }
    }

    fn handle_scan_events(&mut self) {
        let mut changed = false;
        while let Some(event) = self.scanner.try_event() {
            match event {
                ScanEvent::Progress(report) => {
                    self.scan_status = format!("Buscando juegos… {} encontrados", report.games);
                    changed = true;
                }
                ScanEvent::Finished(report) => {
                    self.scan_status = match report.games {
                        0 => "Tu biblioteca está lista · Carga o descarga un juego".to_owned(),
                        1 => "Biblioteca al día · 1 juego guardado".to_owned(),
                        n if report.added_or_changed > 0 => {
                            format!(
                                "Biblioteca al día · {n} juegos ({} nuevos)",
                                report.added_or_changed
                            )
                        }
                        n => format!("Biblioteca al día · {n} juegos listos"),
                    };
                    changed = true;
                }
                ScanEvent::Failed { error, .. } => {
                    self.scan_status = format!("Error al actualizar biblioteca: {error}");
                }
                ScanEvent::Idle => {
                    self.scanning = false;
                }
            }
        }
        if changed {
            self.refresh();
        }
    }

    /// Instalaciones terminadas: actualizar caché y abrir el juego pendiente.
    fn handle_installs(&mut self) {
        let mut any_done = false;
        for system in System::ALL {
            if !self.is_installed(system)
                && let Some(InstallState::Done(_)) = self.installs.state(system.package())
            {
                any_done = true;
            }
        }
        if !self.arcade_dats_reloaded
            && matches!(
                self.installs.state(Package::ArcadeDats),
                Some(InstallState::Done(_))
            )
        {
            self.arcade_dats_reloaded = true;
            self.system_view.audit_cache = None;
            spawn_reload_arcade_dats(&self.paths.system_dir, &self.arcade_dats, &self.ctx);
        }
        if any_done {
            self.refresh_installed();
            self.system_view.audit_cache = None;
            if let Some(game) = self.pending_launch.take() {
                self.launch(&game);
            }
        }
        if let Some(game) = self.pending_launch.clone() {
            if game.system == System::Ps3.id() {
                match self.installs.state(Package::Ps3Firmware) {
                    Some(InstallState::Done(_)) => {
                        self.pending_launch = None;
                        self.launch(&game);
                    }
                    Some(InstallState::Failed(error)) => {
                        self.status = format!("No se pudo instalar el firmware PS3: {error}");
                        self.pending_launch = None;
                    }
                    _ => {}
                }
            } else if let Some(system) = System::from_id(&game.system)
                && let Some(InstallState::Failed(error)) = self.installs.state(system.package())
            {
                self.status = format!(
                    "No se pudo instalar {}: {error}",
                    system.package().display_name()
                );
                self.pending_launch = None;
            }
        }
        if self
            .pending_launch
            .as_ref()
            .is_some_and(|g| g.system == System::Arcade.id())
        {
            let game = self.pending_launch.as_ref().cloned().unwrap();
            let pref = game
                .preferred_core
                .as_deref()
                .and_then(|c| ArcadeEngine::from_id(c).core_name());
            if let Some(core) = pref {
                match self.installs.state(Package::LibretroCore(core)) {
                    Some(InstallState::Done(_)) => {
                        self.pending_launch = None;
                        self.launch(&game);
                    }
                    Some(InstallState::Failed(error)) => {
                        self.status = format!("No se pudo instalar el núcleo {core}: {error}");
                        self.pending_launch = None;
                    }
                    _ => {}
                }
            }
        }
    }

    fn navigation(&mut self) -> Vec<Nav> {
        // egui puede repetir la pasada en el mismo frame (al descartar uno) con
        // la MISMA entrada: si se leyera también ahí, una pulsación contaría
        // dos veces. El estado de Titanyx vive fuera de egui, así que basta
        // con la primera pasada.
        if self.ctx.current_pass_index() > 0 {
            return Vec::new();
        }
        if self.poll_control_capture() {
            return Vec::new();
        }
        let focused = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let mut navs = nav::keyboard(&self.ctx);
        navs.extend(self.gamepad.poll(focused));
        if !navs.is_empty() {
            tracing::debug!(?navs, pass = self.ctx.cumulative_pass_nr(), screen = ?self.screen, "navegación");
        }
        // Sondeo del mando: ~30 Hz solo con la ventana en primer plano.
        if focused && self.gamepad.is_active() {
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        navs
    }
}

impl eframe::App for App {
    /// Lógica sin dibujo: se ejecuta antes de `ui` en cada repintado.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.updater.take_close_requested() {
            if self.session.is_some() {
                self.exit_active_game();
            }
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        self.handle_session_events();
        self.handle_scan_events();
        self.handle_installs();
        if self.background.drain_updates() {
            self.thumbnails.clear();
            self.refresh();
        }
        if let Some((imported, notices, errors, job_outcomes)) = self.vault.take_completed() {
            for (job_key, outcome) in job_outcomes {
                let state = match outcome {
                    Ok(()) => plugins::JobState::Done,
                    Err(err) => plugins::JobState::Failed(err),
                };
                self.plugins.set_job_state(&job_key, state);
            }
            if imported > 0 || !notices.is_empty() {
                let rpcs3_hdd = self.rpcs3_hdd_dir();
                if rpcs3_hdd.is_dir() {
                    let _ = self.catalog.add_folder(&rpcs3_hdd);
                }
                self.scanner.scan_all();
                self.scanning = true;
            }
            if imported > 0 {
                self.status = if imported == 1 {
                    "1 juego guardado en la biblioteca de Titanyx".to_owned()
                } else {
                    format!("{imported} juegos guardados en la biblioteca de Titanyx")
                };
            }
            if let Some(last_notice) = notices.last() {
                self.status = last_notice.clone();
            }
            if let Some(first_err) = errors.first() {
                self.status = format!("No se pudo importar: {first_err}");
            }
        }
        let (plugins_changed, games_added, local_files) = self.plugins.take_changes();
        if plugins_changed {
            self.reload_plugins();
        }
        if let Some((ok, message)) = self.plugins.take_local_install_notice() {
            self.status = message;
            if ok {
                self.plugins_view.tab = PluginsTab::Installed;
            }
        }
        if games_added {
            self.homebrew_downloaded();
        }
        if !local_files.is_empty() {
            self.local_downloads_added(local_files);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.ctx.input(|i| i.viewport().close_requested()) && self.session.is_some() {
            self.exit_active_game();
        }

        let is_playing = self.screen == Screen::Playing && self.playing.is_some();
        let navs = if is_playing {
            Vec::new()
        } else {
            self.navigation()
        };

        // Barra superior: siempre de 48 px, salvo en pantalla completa durante juego (aparece al acercar el ratón arriba).
        let show_titlebar = !is_playing
            || self.playing.as_ref().is_none_or(|p| {
                !p.fullscreen || p.fullscreen_bar_revealed || p.show_settings || p.paused
            });
        if show_titlebar {
            let live_fps = if self.settings.show_fps {
                self.session
                    .as_ref()
                    .and_then(|s| s.shm.as_ref())
                    .map(|shm| shm.fps())
            } else {
                None
            };
            let upd_state = self.updater.state();
            let upd_pill_text: Option<(String, bool)> = match &upd_state {
                UpdateState::Available(info) => {
                    Some((format!("Actualizar v{}", info.version), true))
                }
                UpdateState::Downloading { done, total, .. } => {
                    let lbl = match total {
                        Some(t) if *t > 0 => {
                            format!("Actualizando {}%", (*done * 100 / *t).min(100))
                        }
                        _ => "Descargando…".to_owned(),
                    };
                    Some((lbl, true))
                }
                UpdateState::Installing { .. } => Some(("Instalando…".to_owned(), true)),
                _ => None,
            };
            let upd_ref = upd_pill_text.as_ref().map(|(s, h)| (s.as_str(), *h));
            let tb_action = if is_playing && let Some(p) = self.playing.as_ref() {
                let info = PlayingTitlebar {
                    game_title: &p.display_title,
                    system: p.system,
                    save_states: p.system.has_save_states(),
                    paused: p.paused,
                    fps: live_fps,
                    settings_open: p.show_settings,
                    fullscreen: p.fullscreen,
                };
                ui::titlebar::show(ui, Some(info), None)
            } else {
                ui::titlebar::show(ui, None, upd_ref)
            };
            match tb_action {
                TitlebarAction::None => {}
                TitlebarAction::TriggerUpdate => match self.updater.state() {
                    UpdateState::Available(_) => {
                        self.updater.start_download_and_install();
                        self.status = "Descargando actualización de Titanyx…".to_owned();
                    }
                    _ => {
                        self.open_settings();
                        self.settings_view.tab = SettingsTab::System;
                    }
                },
                TitlebarAction::ExitGame => self.exit_active_game(),
                TitlebarAction::TogglePause => self.toggle_playing_pause(),
                TitlebarAction::QuickSave => self.send_quick_save(),
                TitlebarAction::QuickLoad => self.send_quick_load(),
                TitlebarAction::ToggleSettingsDrawer => {
                    if let Some(p) = self.playing.as_mut() {
                        p.show_settings = !p.show_settings;
                    }
                }
                TitlebarAction::ToggleFullscreen => self.toggle_playing_fullscreen(),
                TitlebarAction::CloseApp => {
                    if self.session.is_some() {
                        self.exit_active_game();
                    }
                    self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        let mut footer = None;
        if !is_playing {
            let vault_snap = self.vault.snapshot();
            let status = if vault_snap.busy {
                vault_snap.progress_text
            } else if !self.status.is_empty() {
                self.status.clone()
            } else {
                self.scan_status.clone()
            };
            let hints: &[(&str, &str)] = if self.show_library {
                &[
                    ("D-Pad", "Navegar"),
                    ("LB/RB", "Filtro"),
                    ("A", "Abrir"),
                    ("B", "Volver"),
                ]
            } else {
                match &self.screen {
                    Screen::Home => &[("D-Pad", "Mover"), ("A", "Abrir")],
                    Screen::Consoles => &[("D-Pad", "Cambiar"), ("A", "Entrar"), ("B", "Volver")],
                    Screen::System(_) => &[
                        ("D-Pad", "Navegar"),
                        ("A", "Seleccionar"),
                        ("Y", "Eliminar"),
                        ("B", "Atrás"),
                    ],
                    Screen::Settings if self.settings_view.tab == SettingsTab::Controls => &[
                        ("D-Pad", "Mover"),
                        ("LB/RB", "Pestaña"),
                        ("A", "Asignar"),
                        ("Y", "Quitar"),
                        ("B", "Atrás"),
                    ],
                    Screen::Settings => &[
                        ("D-Pad", "Mover"),
                        ("LB/RB", "Pestaña"),
                        ("A", "Cambiar"),
                        ("B", "Atrás"),
                    ],
                    Screen::Plugins => &[
                        ("D-Pad", "Lista"),
                        ("LB/RB", "Pestaña"),
                        ("A", "Acción"),
                        ("Y", "Quitar"),
                        ("B", "Atrás"),
                    ],
                    Screen::Catalog(_) => &[("D-Pad", "Lista"), ("A", "Descargar"), ("B", "Atrás")],
                    Screen::LocalPlugin(_) => &[
                        ("D-Pad", "Navegar"),
                        ("LB/RB", "Consola"),
                        ("A", "Descargar/Elegir"),
                        ("B", "Atrás"),
                    ],
                    Screen::Playing => &[],
                }
            };
            footer = Some((status, hints));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui::theme::bg()))
            .show(ui, |ui| {
                if is_playing {
                    return self.playing_screen(ui);
                }
                // Las escenas llenan la ventana; el contenido empieza bajo la
                // barra y, en los menús, acaba sobre el pie.
                self.window = ui.max_rect();
                let mut area = self.window;
                area.min.y += ui::titlebar::HEIGHT;
                let scene = !self.show_library
                    && matches!(
                        self.screen,
                        Screen::Home | Screen::Consoles | Screen::System(_)
                    );
                if !scene {
                    area.max.y -= 46.0;
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    if self.show_library {
                        return self.library_screen(ui, &navs);
                    }
                    match self.screen.clone() {
                        Screen::Home => self.home_screen(ui, &navs),
                        Screen::Consoles => self.consoles_screen(ui, &navs),
                        Screen::System(system) => self.system_screen(ui, system, &navs),
                        Screen::Playing => {}
                        Screen::Settings => self.settings_screen(ui, &navs),
                        Screen::Plugins => self.plugins_screen(ui, &navs),
                        Screen::Catalog(id) => self.catalog_screen(ui, &id, &navs),
                        Screen::LocalPlugin(id) => self.local_plugin_screen(ui, &id, &navs),
                    }
                });
                if let Some((status, hints)) = &footer {
                    ui::footer_over(ui.painter(), self.window, status, hints);
                }
            });
    }
}

fn spawn_reload_arcade_dats(
    system_dir: &std::path::Path,
    slot: &Arc<Mutex<Option<Arc<ArcadeDatIndex>>>>,
    ctx: &egui::Context,
) {
    let dir = system_dir.to_path_buf();
    let dst = Arc::clone(slot);
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("arcade-dats".into())
        .spawn(move || {
            let index = ArcadeDatIndex::load_or_build(&dir).map(Arc::new);
            if let Ok(mut guard) = dst.lock() {
                *guard = index;
            }
            ctx.request_repaint();
        });
}
