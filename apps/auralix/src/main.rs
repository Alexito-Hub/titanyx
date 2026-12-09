//! Proceso launcher. Nunca carga un núcleo: solo UI, catálogo, escáner,
//! instalaciones y scraper.
//! Hilos: UI (egui), `library-scan`, `installs` y `background` (red del scraper).

mod background;
mod installs;
mod nav;
mod plugins;
mod scanner;
mod settings;
mod thumbnails;
mod ui;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use auralix_ipc::FromRunner;
use auralix_launcher::{EmulatorsConfig, GameSession, Paths, SessionEvent, System};
use auralix_library::{Catalog, GameEntry};
use eframe::egui;

use auralix_plugins::PluginKind;
use auralix_plugins::store::{InstalledPlugin, Store};
use installs::{InstallState, Installs};
use plugins::PluginService;
use settings::Settings;
use nav::{GamepadNav, Nav};
use scanner::ScanEvent;
use thumbnails::ThumbnailCache;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Filas que se piden a SQLite por página; la UI solo dibuja las visibles.
const PAGE_SIZE: u32 = 500;

fn main() -> anyhow::Result<()> {
    // `RUST_LOG=auralix=debug` para depurar; por defecto, solo `info`.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let dirs = directories::ProjectDirs::from("dev", "Auralix", "Auralix")
        .ok_or_else(|| anyhow::anyhow!("sin directorio de usuario"))?;
    let data = dirs.data_dir().to_path_buf();
    std::fs::create_dir_all(&data)?;

    let catalog_path = data.join("library.sqlite");
    let catalog = Catalog::open(&catalog_path)?;
    // `--add-folder <ruta>` / `--remove-folder <ruta>` (repetibles): gestionan
    // carpetas sin pasar por la UI; útil en instalaciones portables y scripts.
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--add-folder" || arg == "--remove-folder" {
            let folder = PathBuf::from(args.next().ok_or_else(|| anyhow::anyhow!("{arg} necesita una ruta"))?);
            let folder = std::fs::canonicalize(&folder).map(strip_verbatim).unwrap_or(folder);
            if arg == "--add-folder" {
                catalog.add_folder(&folder)?;
            } else {
                catalog.remove_folder(&folder)?;
            }
        }
    }
    let background = background::spawn(catalog_path.clone(), data.join("media"))?;

    let exe_dir = std::env::current_exe()?.parent().map(PathBuf::from).unwrap_or_default();
    let paths = Paths {
        runner_exe: exe_dir.join(format!("auralix-runner{}", std::env::consts::EXE_SUFFIX)),
        cores_dir: data.join("cores"),
        emulators_dir: data.join("emulators"),
        system_dir: data.join("system"),
        saves_dir: data.join("saves"),
    };

    // Rutas y argumentos de PCSX2, Dolphin, RPCS3 y shadPS4.
    let emulators = EmulatorsConfig::load_or_create(&data.join("emulators.toml"))?;
    let settings = Settings::load(&data.join("settings.toml"));
    let plugin_store = Store::new(data.join("plugins"));
    let homebrew_root = data.join("homebrew");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Auralix")
            .with_inner_size([1280.0, 760.0])
            .with_min_inner_size([960.0, 600.0])
            // Sin marco del sistema: la barra de título la dibuja Auralix.
            .with_decorations(false),
        ..Default::default()
    };
    eframe::run_native(
        "Auralix",
        options,
        Box::new(move |cc| {
            ui::theme::install_fonts(&cc.egui_ctx);
            ui::theme::apply(&cc.egui_ctx);
            let scanner = scanner::spawn(catalog_path, cc.egui_ctx.clone())?;
            // Al abrir: detectar juegos nuevos o borrados desde la última vez.
            scanner.scan_all();
            let installs = Installs::spawn(paths.install_dirs(), cc.egui_ctx.clone())?;
            let plugins = PluginService::spawn(plugin_store, homebrew_root, cc.egui_ctx.clone())?;
            let mut app = App {
                plugins,
                settings,
                installed_plugins: Vec::new(),
                plugins_view: PluginsView::default(),
                catalog_view: CatalogView::default(),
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
                scan_status: "Buscando juegos en tus carpetas…".to_owned(),
                folders: Vec::new(),
                counts: HashMap::new(),
                installed: HashMap::new(),
                games: Vec::new(),
                thumbnails: ThumbnailCache::new(96),
                session: None,
                pending_launch: None,
                status: String::new(),
            };
            app.refresh();
            app.refresh_installed();
            app.reload_plugins();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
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
    Plugins,
    /// Catálogo homebrew de un plugin instalado (por `id`).
    Catalog(String),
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
}

pub struct App {
    pub plugins: PluginService,
    pub settings: Settings,
    /// Plugins instalados (se releen solo cuando cambian).
    pub installed_plugins: Vec<InstalledPlugin>,
    pub plugins_view: PluginsView,
    pub catalog_view: CatalogView,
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
    pub folders: Vec<PathBuf>,
    pub counts: HashMap<String, u32>,
    /// Caché de "¿está instalado lo que necesita?" (evita tocar el disco cada frame).
    pub installed: HashMap<System, bool>,
    pub games: Vec<GameEntry>,
    pub thumbnails: ThumbnailCache,
    pub session: Option<GameSession>,
    /// Juego elegido mientras se instalaba su emulador: se abre al terminar.
    pub pending_launch: Option<GameEntry>,
    pub status: String,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("screen", &self.screen).finish_non_exhaustive()
    }
}

impl App {
    /// Relee carpetas, recuentos y (en la pantalla de sistema) sus juegos.
    pub fn refresh(&mut self) {
        let result = (|| -> Result<(), auralix_library::LibraryError> {
            self.folders = self.catalog.folders()?;
            self.counts = self.catalog.count_by_system()?.into_iter().collect();
            if let Screen::System(system) = self.screen {
                self.games = self.catalog.page(system.id(), "", PAGE_SIZE)?;
                self.system_view.selected = self.system_view.selected.min(self.games.len().saturating_sub(1));
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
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

    /// Relee los plugins instalados y reaplica el tema activo (o el de serie
    /// si el plugin desapareció, por ejemplo porque el registro lo retiró).
    pub fn reload_plugins(&mut self) {
        self.installed_plugins = self.plugins.store.list();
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

    /// Juegos homebrew descargados: su carpeta entra en la biblioteca.
    fn homebrew_downloaded(&mut self) {
        let root = self.plugins.homebrew_root.clone();
        if let Err(error) = self.catalog.add_folder(&root) {
            self.status = error.to_string();
            return;
        }
        self.scanner.scan_folder(&root);
        self.scanning = true;
        self.refresh();
    }

    pub fn go_home(&mut self) {
        self.screen = Screen::Home;
        self.games.clear();
        self.thumbnails.clear();
    }

    pub fn add_folder(&mut self) {
        let Some(folder) = rfd::FileDialog::new().set_title("Elige una carpeta con tus juegos").pick_folder() else {
            return;
        };
        match self.catalog.add_folder(&folder) {
            Ok(true) => {
                self.scanner.scan_folder(&folder);
                self.scanning = true;
                self.scan_status = format!("Buscando juegos en {}…", folder.display());
                self.refresh();
            }
            Ok(false) => self.status = "Esa carpeta ya está en la biblioteca".to_owned(),
            Err(error) => self.status = error.to_string(),
        }
    }

    pub fn remove_folder(&mut self, folder: &PathBuf) {
        match self.catalog.remove_folder(folder) {
            Ok(removed) => {
                self.status = format!("Carpeta quitada: {removed} juegos fuera del catálogo (el disco no se toca)");
            }
            Err(error) => self.status = error.to_string(),
        }
        self.refresh();
    }

    pub fn launch(&mut self, game: &GameEntry) {
        if self.session.is_some() {
            return;
        }
        let Some(system) = System::from_id(&game.system) else { return };
        if !self.is_installed(system) {
            self.installs.request(system.package());
            self.pending_launch = Some(game.clone());
            self.status = format!("Instalando {}… «{}» se abrirá al terminar", system.package().display_name(), game.title);
            return;
        }
        // Los hilos de la sesión despiertan a la UI cuando hay novedades.
        let ctx = self.ctx.clone();
        let notify = Arc::new(move || ctx.request_repaint());
        match auralix_launcher::launch(system, game.path.as_ref(), &self.paths, &self.emulators, notify) {
            Ok(session) => {
                // Mientras se juega, el launcher suelta lo que no necesita.
                self.thumbnails.clear();
                self.background.pause();
                self.gamepad.suspend();
                self.status = format!("Jugando: {}", game.title);
                self.session = Some(session);
            }
            Err(error) => self.status = error.to_string(),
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
                    self.status = format!("Estado guardado en la ranura {slot}");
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
        if finished {
            self.session = None;
            self.background.resume();
            self.gamepad.resume();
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
                    self.scan_status = format!(
                        "Biblioteca al día: {} juegos en {} ({} nuevos)",
                        report.games,
                        report.folder.display(),
                        report.added_or_changed
                    );
                    changed = true;
                }
                ScanEvent::Failed { folder, error } => {
                    self.scan_status = format!("{}: {error}", folder.display());
                }
                ScanEvent::Idle => {
                    self.scanning = false;
                    if self.folders.is_empty() {
                        self.scan_status = "Añade tus juegos desde Biblioteca".to_owned();
                    }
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
        // dos veces. El estado de Auralix vive fuera de egui, así que basta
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
            self.refresh();
        }
        let (plugins_changed, games_added) = self.plugins.take_changes();
        if plugins_changed {
            self.reload_plugins();
        }
        if games_added {
            self.homebrew_downloaded();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let navs = self.navigation();
        ui::titlebar::show(ui);

        let status = if !self.status.is_empty() { self.status.clone() } else { self.scan_status.clone() };
        let hints: &[(&str, &str)] = match &self.screen {
            Screen::Home => &[("A", "Abrir")],
            Screen::System(_) => &[("A", "Jugar"), ("B", "Atrás")],
            Screen::Plugins => &[("A", "Acción"), ("Y", "Quitar"), ("B", "Atrás")],
            Screen::Catalog(_) => &[("A", "Descargar"), ("B", "Atrás")],
        };
        ui::footer(ui, &status, hints);

        if self.show_library {
            self.library_modal(ui, &navs);
        }
        let navs = if self.show_library { Vec::new() } else { navs };

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui::theme::bg()))
            .show(ui, |ui| match self.screen.clone() {
                Screen::Home => self.home_screen(ui, &navs),
                Screen::System(system) => self.system_screen(ui, system, &navs),
                Screen::Plugins => self.plugins_screen(ui, &navs),
                Screen::Catalog(id) => self.catalog_screen(ui, &id, &navs),
            });
    }
}
