//! Proceso launcher. Nunca carga un núcleo: solo UI, catálogo, escáner,
//! instalaciones y scraper.
//! Hilos: UI (egui), `library-scan`, `installs` y `background` (red del scraper).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod background;
mod embed;
mod installs;
mod migrate;
mod nav;
mod plugins;
mod scanner;
mod sdl_runtime;
mod settings;
mod thumbnails;
mod ui;
mod vault;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use titanyx_ipc::{FromRunner, ToRunner};
use titanyx_launcher::{EmulatorsConfig, GameSession, LaunchOptions, Paths, SessionEvent, System};
use titanyx_library::{Catalog, GameEntry};
use eframe::egui;

use titanyx_plugins::PluginKind;
use titanyx_plugins::local::{InstalledLocalPlugin, LocalSourceInput, LocalStore, is_archive_path};
use titanyx_plugins::store::{InstalledPlugin, Store};
use installs::{InstallState, Installs};
use plugins::PluginService;
use settings::{HardwareProfile, Settings};
use nav::{GamepadNav, Nav};
use scanner::ScanEvent;
use thumbnails::{RemoteThumbCache, ThumbnailCache};
use ui::playing::PlayingState;
use ui::settings::SettingsView;
use ui::titlebar::{PlayingTitlebar, TitlebarAction};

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
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    // Migra los datos del nombre anterior (Auralix) si hace falta.
    let data = migrate::resolve_data_dir()?;
    std::fs::create_dir_all(&data)?;

    let catalog_path = data.join("library.sqlite");
    let catalog = Catalog::open(&catalog_path)?;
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
            let folder = PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("{arg} necesita una ruta"))?);
            let folder = std::fs::canonicalize(&folder).map(strip_verbatim).unwrap_or(folder);
            if arg == "--add-folder" {
                catalog.add_folder(&folder)?;
            } else {
                catalog.remove_folder(&folder)?;
            }
        } else if arg == "--install-local-plugin" {
            let path = PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("{arg} necesita una ruta"))?);
            let installed = local_store.install_from_path(&path, &current_version)?;
            println!("Plugin local instalado: {} ({})", installed.manifest.name, installed.manifest.id);
            cli_plugin_action = true;
        } else if arg == "--remove-local-plugin" {
            let id = args.next().ok_or_else(|| anyhow::anyhow!("{arg} necesita un id"))?;
            local_store.remove(&id)?;
            println!("Plugin local eliminado: {id}");
            cli_plugin_action = true;
        } else {
            // Doble clic en un `.titanyx-plugin` o `.auralix-plugin` (asociación de Windows): instalar y abrir Plugins.
            let candidate = PathBuf::from(&arg);
            if candidate.is_file() && is_archive_path(&candidate) {
                match local_store.install_from_path(&candidate, &current_version) {
                    Ok(installed) => {
                        open_installed_notice = Some(format!("Plugin local instalado: {}", installed.manifest.name));
                    }
                    Err(error) => {
                        open_installed_notice = Some(format!("No se pudo instalar el plugin: {error}"));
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

    // Rutas y argumentos de PCSX2, Dolphin, RPCS3 y shadPS4.
    let emulators = EmulatorsConfig::load_or_create(&data.join("emulators.toml"))?;
    let settings_path = data.join("settings.toml");
    let settings = Settings::load(&settings_path);
    if !settings_path.is_file() {
        settings.save();
    }
    let plugin_store = Store::new(data.join("plugins"));
    let homebrew_root = data.join("homebrew");
    let vault_dir = data.join("games");
    std::fs::create_dir_all(&vault_dir)?;
    let vault_dir = std::fs::canonicalize(&vault_dir).map(strip_verbatim).unwrap_or(vault_dir);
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
    // Carpetas externas que versiones anteriores vigilaban (p. ej. Descargas): sus juegos se
    // copian a la bóveda y la carpeta deja de vigilarse, así vaciarla ya no borra nada.
    let mut external_dirs = Vec::new();
    for folder in catalog.folders().unwrap_or_default() {
        if folder == vault_dir {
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
            let host_hwnd = embed::extract_host_hwnd(cc);
            let hardware = HardwareProfile::detect(embed::extract_gpu_name(cc));
            let vault = vault::VaultHandle::spawn(
                vault_dir,
                paths.system_dir.clone(),
                paths.emulators_dir.join("pcsx2").join("bios"),
                cc.egui_ctx.clone(),
            )?;
            if !legacy_dirs.is_empty() {
                vault.migrate_legacy(legacy_dirs);
            }
            for folder in external_dirs {
                vault.import_folder(folder, None);
            }
            vault.repair_ps1_sbi();
            let background = background::spawn(catalog_path.clone(), media_dir.clone(), cc.egui_ctx.clone())?;
            let remote_thumbs = RemoteThumbCache::new(media_dir.join("plugin-thumbs"), cc.egui_ctx.clone());
            let scanner = scanner::spawn(catalog_path, cc.egui_ctx.clone())?;
            // Al abrir: detectar juegos nuevos o borrados desde la última vez.
            scanner.scan_all();
            let installs = Installs::spawn(paths.install_dirs(), cc.egui_ctx.clone())?;
            let plugins = PluginService::spawn(plugin_store, local_store, homebrew_root, cc.egui_ctx.clone())?;
            let mut app = App {
                plugins,
                vault,
                settings,
                hardware,
                host_hwnd,
                installed_plugins: Vec::new(),
                installed_local_plugins: Vec::new(),
                plugins_view: PluginsView::default(),
                catalog_view: CatalogView::default(),
                local_plugin_view: LocalPluginView::default(),
                library_view: LibraryView::default(),
                settings_view: SettingsView::default(),
                settings_return_screen: None,
                ctx: cc.egui_ctx.clone(),
                catalog,
                paths,
                emulators,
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
            egui::IconData { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }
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

#[derive(Debug, Default)]
pub struct PluginsView {
    pub tab: PluginsTab,
    pub selected: usize,
}

#[derive(Debug, Default)]
pub struct CatalogView {
    pub selected: usize,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeFocus {
    #[default]
    Tiles,
    Shortcut(usize),
}

#[derive(Debug, Default)]
pub struct HomeState {
    pub selected: usize,
    pub focus: HomeFocus,
}

#[derive(Debug, Default)]
pub struct SystemView {
    pub selected: usize,
    /// Columnas de la cuadrícula en el último frame (para navegar arriba/abajo).
    pub columns: usize,
    /// Confirmación inline antes de borrar el juego con este `id`.
    pub confirm_delete: Option<i64>,
    /// Caché de estado de guardado `(game_id, has_resume, has_mcd)` para evitar E/S por frame.
    pub save_cache: Option<(i64, bool, bool)>,
}

#[derive(Debug)]
pub struct LibraryView {
    pub query: String,
    pub system_filter: Option<System>,
    pub confirm_delete: Option<i64>,
    pub games: Vec<GameEntry>,
    pub storage_bytes: u64,
    pub dirty: bool,
}

impl Default for LibraryView {
    fn default() -> Self {
        Self {
            query: String::new(),
            system_filter: None,
            confirm_delete: None,
            games: Vec::new(),
            storage_bytes: 0,
            dirty: true,
        }
    }
}

pub struct App {
    pub plugins: PluginService,
    pub vault: vault::VaultHandle,
    pub settings: Settings,
    pub hardware: HardwareProfile,
    pub host_hwnd: isize,
    /// Plugins instalados (se releen solo cuando cambian).
    pub installed_plugins: Vec<InstalledPlugin>,
    /// Plugins locales privados instalados por el usuario.
    pub installed_local_plugins: Vec<InstalledLocalPlugin>,
    pub plugins_view: PluginsView,
    pub catalog_view: CatalogView,
    pub local_plugin_view: LocalPluginView,
    pub library_view: LibraryView,
    pub settings_view: SettingsView,
    pub settings_return_screen: Option<Screen>,
    pub ctx: egui::Context,
    pub catalog: Catalog,
    pub paths: Paths,
    pub emulators: EmulatorsConfig,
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
    pub remote_thumbs: RemoteThumbCache,
    pub session: Option<GameSession>,
    pub playing: Option<PlayingState>,
    /// Juego elegido mientras se instalaba su emulador: se abre al terminar.
    pub pending_launch: Option<GameEntry>,
    /// Reinicio automático al cambiar resolución/API gráfica de PS2 en medio de una partida.
    pub pending_restart: Option<(GameEntry, bool)>,
    pub status: String,
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            if let Some(playing) = &self.playing
                && let Some(embed) = &playing.embed
            {
                let _ = embed.request_graceful_close();
            }
            session.stop();
        }
    }
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("screen", &self.screen).finish_non_exhaustive()
    }
}

impl App {
    /// Relee recuentos y juegos desde SQLite.
    pub fn refresh(&mut self) {
        let result = (|| -> Result<(), titanyx_library::LibraryError> {
            self.counts = self.catalog.count_by_system()?.into_iter().collect();
            if let Screen::System(system) = self.screen {
                self.games = self.catalog.page(system.id(), "", PAGE_SIZE)?;
                self.system_view.selected = self.system_view.selected.min(self.games.len().saturating_sub(1));
                self.system_view.save_cache = None;
                if let Some(cid) = self.system_view.confirm_delete
                    && !self.games.iter().any(|g| g.id == cid)
                {
                    self.system_view.confirm_delete = None;
                }
            }
            self.library_view.dirty = true;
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
        match self.catalog.query_games(sys_id, &self.library_view.query, PAGE_SIZE) {
            Ok(list) => self.library_view.games = list,
            Err(error) => self.status = error.to_string(),
        }
        self.library_view.storage_bytes = self.catalog.total_storage_bytes().unwrap_or(0);
        self.library_view.dirty = false;
    }

    pub fn open_library(&mut self) {
        self.library_view.confirm_delete = None;
        self.library_view.dirty = true;
        self.show_library = true;
    }

    /// Abre un selector de archivos de juegos (ROM, ISO, CHD, CUE, ZIP, 7Z…) y los copia a la bóveda interna.
    pub fn import_games_dialog(&mut self, hint: Option<System>) {
        let title = match hint {
            Some(sys) => format!("Cargar juego de {} en Titanyx", ui::home::system_title(sys)),
            None => "Cargar juegos en Titanyx (se copiarán a tu biblioteca)".to_owned(),
        };
        let Some(files) = rfd::FileDialog::new()
            .set_title(title)
            .add_filter(
                "Juegos y ROMs compatibles",
                &[
                    "iso", "chd", "cue", "pbp", "rvz", "wia", "wbfs", "wad", "gcz", "ciso", "gcm",
                    "sfc", "smc", "fig", "swc", "gba", "nes", "fds", "unf", "unif", "zip", "7z",
                    "bin", "img",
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
        match self.catalog.remove_game(game.id) {
            Ok(Some(removed)) => {
                if let Err(err) = vault::delete_game_on_disk(&self.vault.root, &removed) {
                    self.status = format!("Quitado del catálogo, pero no se pudo borrar el archivo: {err}");
                } else {
                    let name = titanyx_launcher::detect::clean_display_title(&removed.title, &removed.system);
                    self.status = format!("Juego eliminado: {name}");
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.status = error.to_string();
            }
        }
        self.system_view.confirm_delete = None;
        self.library_view.confirm_delete = None;
        self.thumbnails.clear();
        self.refresh();
    }

    pub fn refresh_installed(&mut self) {
        let dirs = self.paths.install_dirs();
        self.installed = System::ALL.iter().map(|&s| (s, dirs.installed(s.package()).is_some())).collect();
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
        // Al entrar, se instala lo que falte sin preguntar.
        if !self.is_installed(system) {
            self.installs.request(system.package());
        }
    }

    /// Abre un plugin local con filtros opcionales de consola/arquitectura.
    pub fn open_local_plugin(&mut self, id: String, for_system: Option<System>) {
        let Some(plugin) = self.installed_local_plugins.iter().find(|p| p.manifest.id == id).cloned() else {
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
            self.installed_plugins.iter().find(|p| p.manifest.id == id).and_then(|p| match p.manifest.kind() {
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
    fn local_downloads_added(&mut self, items: Vec<(PathBuf, Option<String>)>) {
        for (path, sys_str) in items {
            let hint = sys_str.as_deref().and_then(System::from_id);
            self.vault.ingest_download(path, hint);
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
        let Some(p) = self.playing.as_mut() else { return };
        p.paused = !p.paused;
        let paused = p.paused;
        if let Some(session) = &self.session {
            session.send(if paused { &ToRunner::Pause } else { &ToRunner::Resume });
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
        let Some(p) = self.playing.as_mut() else { return };
        p.fullscreen = !p.fullscreen;
        p.fullscreen_bar_revealed = false;
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(p.fullscreen));
    }

    pub fn exit_active_game(&mut self) {
        let Some(session) = &self.session else {
            self.screen = Screen::Home;
            return;
        };
        if session.is_embedded_shm() {
            if let Some(p) = self.playing.as_mut() {
                p.closing_since = Some(Instant::now());
            }
            session.stop();
        } else {
            let sent_close = self
                .playing
                .as_ref()
                .and_then(|p| p.embed.as_ref())
                .is_some_and(|e| e.request_graceful_close());
            if let Some(p) = self.playing.as_mut() {
                p.closing_since = Some(Instant::now());
                if let Some(e) = p.embed.as_mut() {
                    e.set_hidden(true);
                }
            }
            if !sent_close {
                session.stop();
            }
        }
    }

    pub fn restart_active_game(&mut self) {
        if let Some(p) = &self.playing {
            self.pending_restart = Some((p.game.clone(), false));
        }
        self.exit_active_game();
    }

    /// Indica si un juego tiene `(estado_para_continuar, memory_card_o_srm_guardada)`.
    pub fn game_save_status(&self, system: System, game: &GameEntry) -> (bool, bool) {
        match system.backend() {
            titanyx_launcher::Backend::Libretro { core } => {
                let saves = titanyx_ipc::GameSavePaths::for_rom(
                    &self.paths.saves_dir.join(core),
                    std::path::Path::new(&game.path),
                );
                (saves.auto_state.is_file(), saves.srm.is_file() || saves.slot(1).is_file())
            }
            titanyx_launcher::Backend::Standalone(titanyx_launcher::Emulator::Pcsx2) => {
                let inis = self.paths.emulators_dir.join("pcsx2").join("inis");
                let has_resume = titanyx_launcher::pcsx2::find_resume_state(
                    &inis,
                    std::path::Path::new(&game.path),
                )
                .is_some();
                let mcd = self.paths.emulators_dir.join("pcsx2").join("memcards").join("Mcd001.ps2");
                (has_resume, mcd.is_file())
            }
            _ => (false, false),
        }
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
        let resume = System::from_id(&game.system).is_some_and(|sys| self.game_save_status(sys, game).0);
        self.launch_mode(game, resume);
    }

    pub fn launch_mode(&mut self, game: &GameEntry, resume_state: bool) {
        if self.session.is_some() {
            return;
        }
        let Some(system) = System::from_id(&game.system) else { return };
        let display_name = titanyx_launcher::detect::clean_display_title(&game.title, &game.system);
        if !self.is_installed(system) {
            self.installs.request(system.package());
            self.pending_launch = Some(game.clone());
            self.status = format!("Instalando {}… «{display_name}» se abrirá al terminar", system.package().display_name());
            return;
        }
        let ctx = self.ctx.clone();
        let notify = Arc::new(move || ctx.request_repaint());
        let options = LaunchOptions {
            resume_state,
            embedded: true,
            auto_save_on_exit: self.settings.auto_save_on_exit,
            volume_pct: self.settings.volume,
            muted: self.settings.muted,
            language_spanish: self.settings.language_spanish,
            pcsx2_perf: Some(self.settings.pcsx2_performance_config(&self.hardware)),
        };
        match titanyx_launcher::launch_with_config(
            system,
            game.path.as_ref(),
            &self.paths,
            &self.emulators,
            &options,
            notify,
        ) {
            Ok(session) => {
                // Mientras se juega, el launcher suelta carátulas y pausa el scraper.
                self.thumbnails.clear();
                self.background.pause();
                self.gamepad.suspend();
                let embed = if session.is_embedded_shm() {
                    None
                } else {
                    Some(embed::EmbeddedViewport::new(self.host_hwnd, session.pid))
                };
                self.playing = Some(PlayingState::new(
                    game.clone(),
                    system,
                    display_name.clone(),
                    self.settings.video_filter,
                    embed,
                ));
                self.screen = Screen::Playing;
                self.status = if resume_state {
                    format!("Continuando: {display_name}")
                } else {
                    format!("Jugando: {display_name}")
                };
                self.session = Some(session);
            }
            Err(titanyx_launcher::LaunchError::MissingBios(bios_dir)) => self.ask_ps2_bios(&bios_dir, game),
            Err(error) => self.status = error.to_string(),
        }
    }

    pub fn has_ps2_bios(&self) -> bool {
        let inis = self.paths.emulators_dir.join("pcsx2").join("inis");
        let bios_dir = titanyx_launcher::pcsx2::bios_dir(&inis);
        titanyx_launcher::pcsx2::find_bios(&inis, &bios_dir).is_some()
    }

    pub fn install_ps2_bios_dialog(&mut self) {
        let inis = self.paths.emulators_dir.join("pcsx2").join("inis");
        let bios_dir = titanyx_launcher::pcsx2::bios_dir(&inis);
        let Some(file) = rfd::FileDialog::new()
            .set_title("Elige tu BIOS de PS2 (.bin, .rom, .zip o .7z)")
            .add_filter("BIOS de PS2", &["bin", "rom", "rom0", "zip", "7z", "BIN", "ROM", "ZIP", "7Z"])
            .add_filter("Todos los archivos", &["*"])
            .pick_file()
        else {
            return;
        };
        match titanyx_launcher::pcsx2::install_bios(&file, &bios_dir) {
            Ok(name) => {
                let _ = titanyx_launcher::pcsx2::write_frontend_config(&inis, &name);
                self.status = format!("BIOS de PS2 ({name}) instalada y lista para jugar");
            }
            Err(error) => self.status = format!("No se pudo usar esa BIOS: {error}"),
        }
    }

    /// La BIOS de PS2 la aporta el usuario (Titanyx nunca la descarga). Se copia
    /// una vez a la carpeta de PCSX2 (acepta `.bin`, `.rom`, `.zip` o `.7z`) y el
    /// juego se abre sin pasar por su interfaz.
    fn ask_ps2_bios(&mut self, bios_dir: &std::path::Path, game: &GameEntry) {
        let Some(file) = rfd::FileDialog::new()
            .set_title("PS2 necesita una BIOS: elige el archivo (.bin, .rom, .zip o .7z)")
            .add_filter("BIOS de PS2", &["bin", "rom", "rom0", "zip", "7z", "BIN", "ROM", "ZIP", "7Z"])
            .add_filter("Todos los archivos", &["*"])
            .pick_file()
        else {
            self.status = "PS2 necesita una BIOS: cárgala con «+ Cargar BIOS» o descárgala desde «Buscar juegos…»".to_owned();
            return;
        };
        match titanyx_launcher::pcsx2::install_bios(&file, bios_dir) {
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
        while let Some(event) = session.try_event() {
            match event {
                SessionEvent::Runner(FromRunner::Started { core, fps }) => {
                    self.status = format!("Jugando · {core} · {fps:.0} fps");
                }
                SessionEvent::Runner(FromRunner::StateSaved { slot }) => {
                    self.status = format!("Progreso guardado en la ranura {slot}");
                }
                SessionEvent::Runner(FromRunner::StateLoaded { slot }) => {
                    self.status = format!("Progreso cargado desde la ranura {slot}");
                }
                SessionEvent::Runner(FromRunner::Error(error)) => self.status = error,
                SessionEvent::Runner(FromRunner::Exited) => {}
                SessionEvent::Exited(status) => {
                    finished = true;
                    self.status = match status.and_then(|s| s.code()) {
                        Some(0) | None => "Juego cerrado".to_owned(),
                        Some(code) => format!("El emulador terminó con código {code}"),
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
            let return_sys = self.playing.as_ref().map(|p| p.system);
            let was_fullscreen = self.playing.as_ref().is_some_and(|p| p.fullscreen);
            self.session = None;
            self.playing = None;
            if was_fullscreen {
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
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
                            format!("Biblioteca al día · {n} juegos ({} nuevos)", report.added_or_changed)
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
        if any_done {
            self.refresh_installed();
            if let Some(game) = self.pending_launch.take() {
                self.launch(&game);
            }
        }
        if let Some(game) = &self.pending_launch
            && let Some(system) = System::from_id(&game.system)
            && let Some(InstallState::Failed(error)) = self.installs.state(system.package())
        {
            self.status = format!("No se pudo instalar {}: {error}", system.package().display_name());
            self.pending_launch = None;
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
        let focused = self.ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let mut navs = nav::keyboard(&self.ctx);
        navs.extend(self.gamepad.poll(focused));
        if !navs.is_empty() {
            tracing::debug!(?navs, pass = self.ctx.cumulative_pass_nr(), screen = ?self.screen, "navegación");
        }
        // Sondeo del mando: ~30 Hz solo con la ventana en primer plano.
        if focused && self.gamepad.is_active() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        navs
    }
}

impl eframe::App for App {
    /// Lógica sin dibujo: se ejecuta antes de `ui` en cada repintado.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_session_events();
        self.handle_scan_events();
        self.handle_installs();
        if self.background.drain_updates() {
            self.thumbnails.clear();
            self.refresh();
        }
        if let Some((imported, notices, errors)) = self.vault.take_completed() {
            if imported > 0 {
                self.scanner.scan_folder(&self.vault.root);
                self.scanning = true;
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
        let navs = if is_playing { Vec::new() } else { self.navigation() };

        // Barra superior: siempre de 48 px, salvo en pantalla completa durante juego (aparece al acercar el ratón arriba).
        let show_titlebar = !is_playing
            || self.playing.as_ref().is_none_or(|p| !p.fullscreen || p.fullscreen_bar_revealed || p.show_settings || p.paused);
        if show_titlebar {
            let live_fps = if self.settings.show_fps {
                self.session.as_ref().and_then(|s| s.shm.as_ref()).map(|shm| shm.fps())
            } else {
                None
            };
            let is_libretro = self.session.as_ref().is_some_and(|s| s.is_embedded_shm());
            let tb_action = if is_playing
                && let Some(p) = self.playing.as_ref()
            {
                let info = PlayingTitlebar {
                    game_title: &p.display_title,
                    system: p.system,
                    is_libretro,
                    paused: p.paused,
                    fps: live_fps,
                    settings_open: p.show_settings,
                    fullscreen: p.fullscreen,
                };
                ui::titlebar::show(ui, Some(info), false)
            } else {
                ui::titlebar::show(ui, None, self.screen != Screen::Settings)
            };
            match tb_action {
                TitlebarAction::None => {}
                TitlebarAction::OpenSettings => self.open_settings(),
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

        if !is_playing {
            let vault_snap = self.vault.snapshot();
            let status = if vault_snap.busy {
                vault_snap.progress_text
            } else if !self.status.is_empty() {
                self.status.clone()
            } else {
                self.scan_status.clone()
            };
            let hints: &[(&str, &str)] = match &self.screen {
                Screen::Home => &[("A", "Abrir")],
                Screen::System(_) => &[("A", "Jugar"), ("Y", "Eliminar"), ("B", "Atrás")],
                Screen::Settings => &[("B", "Atrás")],
                Screen::Plugins => &[("A", "Acción"), ("Y", "Quitar"), ("B", "Atrás")],
                Screen::Catalog(_) => &[("A", "Descargar"), ("B", "Atrás")],
                Screen::LocalPlugin(_) => &[("A", "Descargar"), ("B", "Atrás")],
                Screen::Playing => &[],
            };
            ui::footer(ui, &status, hints);
        }

        if self.show_library {
            self.library_modal(ui, &navs);
        }
        let navs = if self.show_library { Vec::new() } else { navs };

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui::theme::bg()))
            .show(ui, |ui| match self.screen.clone() {
                Screen::Home => self.home_screen(ui, &navs),
                Screen::System(system) => self.system_screen(ui, system, &navs),
                Screen::Playing => self.playing_screen(ui),
                Screen::Settings => self.settings_screen(ui, &navs),
                Screen::Plugins => self.plugins_screen(ui, &navs),
                Screen::Catalog(id) => self.catalog_screen(ui, &id, &navs),
                Screen::LocalPlugin(id) => self.local_plugin_screen(ui, &id, &navs),
            });
    }
}
