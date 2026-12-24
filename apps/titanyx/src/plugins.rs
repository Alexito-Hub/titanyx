//! Servicio de plugins (hilo `plugins`, tokio `current_thread`):
//! lee el índice firmado del registro, instala plugins verificados,
//! descarga juegos de catálogos homebrew y ejecuta plugins locales privados
//! instalados explícitamente por el usuario.
//!
//! Si `REGISTRY_URL` u `OFFICIAL_KEYS` estuvieran vacíos, la pantalla
//! mostraría «no disponible».
//! En builds de depuración se puede apuntar a un registro local firmado:
//!   TITANYX_DEV_REGISTRY=<carpeta con index.json, index.json.sig y plugins/>
//!   TITANYX_DEV_REGISTRY_KEY=<id-clave>:<64 hex de la clave pública>

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use eframe::egui;
use futures_util::StreamExt;
use titanyx_installer::Progress;
use titanyx_plugins::local::{
    InstalledLocalPlugin, LocalDiscoverResponse, LocalResource, LocalSourceInput, LocalStore,
    LocalStreamEvent, parse_discover_json, parse_stream_event,
};
use titanyx_plugins::registry::{self, IndexEntry, RegistryIndex, TrustedKey};
use titanyx_plugins::store::{MAX_MANIFEST_BYTES, Store};
use titanyx_plugins::{CatalogGame, MAX_DOWNLOAD_BYTES};

/// URL del registro oficial (Worker de Cloudflare delante del bucket R2).
const REGISTRY_URL: Option<&str> =
    Some("https://auralix-plugins-registry.alessandrovillogas02.workers.dev");
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone)]
enum Source {
    Http {
        base: String,
    },
    /// Solo en builds de depuración.
    Dir(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum IndexState {
    NotConfigured,
    Loading,
    Ready(Arc<RegistryIndex>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LocalCatalogState {
    Idle,
    Loading,
    Ready(Arc<LocalDiscoverResponse>),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Running(Option<f32>),
    Failed(String),
    Done,
}

#[derive(Debug)]
enum Job {
    Refresh,
    Install(IndexEntry),
    DownloadGame {
        plugin: String,
        game: CatalogGame,
        target: PathBuf,
    },
}

#[derive(Debug)]
struct Shared {
    index: IndexState,
    /// Clave: `install:<id>`, `game:<ruta destino>` o `local-dl:<plugin>:<url>`.
    jobs: HashMap<String, JobState>,
    /// Resultado de `discover` por `id` de plugin local.
    local_catalogs: HashMap<String, LocalCatalogState>,
    /// Se activa cuando cambian los plugins instalados o hay juegos nuevos.
    installed_changed: bool,
    games_added: bool,
    /// Archivos recién descargados por plugins locales `(job_key, ruta_descargada, sistema_sugerido)` para mover a la bóveda.
    local_downloads_added: Vec<(String, PathBuf, Option<String>)>,
    /// Aviso tras instalar un paquete de plugin local en segundo plano.
    local_install_notice: Option<(bool, String)>,
}

#[derive(Debug, Clone)]
pub struct PluginService {
    shared: Arc<Mutex<Shared>>,
    jobs: tokio::sync::mpsc::UnboundedSender<Job>,
    ctx: egui::Context,
    pub store: Store,
    pub local_store: LocalStore,
    pub homebrew_root: PathBuf,
}

impl PluginService {
    pub fn spawn(
        store: Store,
        local_store: LocalStore,
        homebrew_root: PathBuf,
        ctx: egui::Context,
    ) -> anyhow::Result<Self> {
        let (source, keys) = source_and_keys();
        let configured = source.is_some() && !keys.is_empty();
        let shared = Arc::new(Mutex::new(Shared {
            index: if configured {
                IndexState::Loading
            } else {
                IndexState::NotConfigured
            },
            jobs: HashMap::new(),
            local_catalogs: HashMap::new(),
            installed_changed: false,
            games_added: false,
            local_downloads_added: Vec::new(),
            local_install_notice: None,
        }));
        let (jobs, mut inbox) = tokio::sync::mpsc::unbounded_channel::<Job>();
        let worker = Worker {
            shared: shared.clone(),
            store: store.clone(),
            source,
            keys,
            ctx: ctx.clone(),
        };
        std::thread::Builder::new()
            .name("plugins".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return tracing::error!("sin runtime para plugins");
                };
                runtime.block_on(async move {
                    let Ok(client) = titanyx_installer::http_client() else {
                        return;
                    };
                    while let Some(job) = inbox.recv().await {
                        worker.run(&client, job).await;
                    }
                });
            })?;
        let service = Self {
            shared,
            jobs,
            ctx,
            store,
            local_store,
            homebrew_root,
        };
        if configured {
            service.refresh();
        }
        Ok(service)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn refresh(&self) {
        if self.lock().index != IndexState::NotConfigured {
            let _ = self.jobs.send(Job::Refresh);
        }
    }

    pub fn index(&self) -> IndexState {
        self.lock().index.clone()
    }

    pub fn job(&self, key: &str) -> Option<JobState> {
        self.lock().jobs.get(key).cloned()
    }

    pub fn local_catalog(&self, plugin_id: &str) -> LocalCatalogState {
        self.lock()
            .local_catalogs
            .get(plugin_id)
            .cloned()
            .unwrap_or(LocalCatalogState::Idle)
    }

    pub fn install(&self, entry: IndexEntry) {
        let key = install_key(&entry.id);
        if self.start(&key) {
            let _ = self.jobs.send(Job::Install(entry));
        }
    }

    pub fn download_game(&self, plugin: &str, game: CatalogGame) {
        let target = game_target(&self.homebrew_root, plugin, &game);
        let key = game_key(&target);
        if self.start(&key) {
            let _ = self.jobs.send(Job::DownloadGame {
                plugin: plugin.to_owned(),
                game,
                target,
            });
        }
    }

    /// Instala un paquete `.titanyx-plugin`, `.auralix-plugin`, `.zip` o
    /// `local-plugin.toml` en un hilo aparte para no bloquear la interfaz.
    pub fn install_local_async(&self, path: PathBuf) {
        let store = self.local_store.clone();
        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new()
            .name("local-plugin-install".into())
            .spawn(move || {
                let result = (|| -> Result<String, String> {
                    let current: semver::Version = env!("CARGO_PKG_VERSION")
                        .parse()
                        .map_err(|_| "versión de Titanyx inválida".to_owned())?;
                    let installed = store
                        .install_from_path(&path, &current)
                        .map_err(|e| e.to_string())?;
                    Ok(installed.manifest.name)
                })();
                let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                match result {
                    Ok(name) => {
                        guard.installed_changed = true;
                        guard.local_install_notice =
                            Some((true, format!("Plugin local instalado: {name}")));
                    }
                    Err(error) => {
                        guard.local_install_notice =
                            Some((false, format!("No se pudo instalar el plugin: {error}")));
                    }
                }
                drop(guard);
                ctx.request_repaint();
            });
    }

    pub fn take_local_install_notice(&self) -> Option<(bool, String)> {
        self.lock().local_install_notice.take()
    }

    /// Ejecuta `<plugin> discover [--query ...] [--system ...] [--lang ...]` en un hilo dedicado.
    pub fn discover_local(
        &self,
        plugin: InstalledLocalPlugin,
        query: Option<String>,
        system: Option<String>,
        language: Option<String>,
    ) {
        let plugin_id = plugin.manifest.id.clone();
        {
            let mut shared = self.lock();
            shared
                .local_catalogs
                .insert(plugin_id.clone(), LocalCatalogState::Loading);
        }
        self.ctx.request_repaint();

        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new()
            .name("local-plugin-discover".into())
            .spawn(move || {
                let outcome = run_local_discover(
                    &plugin,
                    query.as_deref(),
                    system.as_deref(),
                    language.as_deref(),
                );
                let state = match outcome {
                    Ok(mut resp) => {
                        resp.items.retain(|it| {
                            it.system
                                .as_deref()
                                .is_none_or(|s| titanyx_launcher::System::from_id(s).is_some())
                        });
                        LocalCatalogState::Ready(Arc::new(resp))
                    }
                    Err(error) => LocalCatalogState::Failed(error),
                };
                shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .local_catalogs
                    .insert(plugin_id, state);
                ctx.request_repaint();
            });
    }

    /// Añade una fuente HTML/DOM al `config.toml` del plugin y recarga la búsqueda.
    pub fn add_local_source(
        &self,
        plugin: InstalledLocalPlugin,
        input: LocalSourceInput,
        query: Option<String>,
        system: Option<String>,
        language: Option<String>,
    ) {
        let plugin_id = plugin.manifest.id.clone();
        {
            let mut shared = self.lock();
            shared
                .local_catalogs
                .insert(plugin_id.clone(), LocalCatalogState::Loading);
        }
        self.ctx.request_repaint();

        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new()
            .name("local-plugin-add-source".into())
            .spawn(move || {
                match run_local_add_source(&plugin, &input) {
                    Ok(()) => {
                        let outcome = run_local_discover(
                            &plugin,
                            query.as_deref(),
                            system.as_deref(),
                            language.as_deref(),
                        );
                        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                        guard.local_install_notice =
                            Some((false, format!("Fuente guardada: {}", input.id.trim())));
                        guard.local_catalogs.insert(
                            plugin_id,
                            match outcome {
                                Ok(mut resp) => {
                                    resp.items.retain(|it| {
                                        it.system.as_deref().is_none_or(|s| {
                                            titanyx_launcher::System::from_id(s).is_some()
                                        })
                                    });
                                    LocalCatalogState::Ready(Arc::new(resp))
                                }
                                Err(error) => LocalCatalogState::Failed(error),
                            },
                        );
                    }
                    Err(error) => {
                        let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
                        guard.local_install_notice =
                            Some((false, format!("No se pudo guardar la fuente: {error}")));
                        guard
                            .local_catalogs
                            .insert(plugin_id, LocalCatalogState::Failed(error));
                    }
                }
                ctx.request_repaint();
            });
    }

    /// Ejecuta `<plugin> download ...` leyendo eventos JSONL de progreso.
    pub fn download_local(&self, plugin: InstalledLocalPlugin, item: LocalResource) {
        let key = local_item_key(&plugin.manifest.id, &item);
        if !self.start(&key) {
            return;
        }
        self.ctx.request_repaint();

        let shared = self.shared.clone();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new().name("local-plugin-download".into()).spawn(move || {
            let result = run_local_download(&plugin, &item, |fraction| {
                shared.lock().unwrap_or_else(|e| e.into_inner()).jobs.insert(key.clone(), JobState::Running(fraction));
                ctx.request_repaint();
            });
            tracing::info!(plugin = %plugin.manifest.id, title = %item.title, ok = result.is_ok(), "descarga plugin local");
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            match result {
                Ok(saved_path) => {
                    guard.jobs.insert(key.clone(), JobState::Running(Some(1.0)));
                    guard.local_downloads_added.push((key, saved_path, item.system.clone()));
                }
                Err(error) => {
                    guard.jobs.insert(key, JobState::Failed(error));
                }
            }
            drop(guard);
            ctx.request_repaint();
        });
    }

    /// Marca el trabajo como en curso; `false` si ya lo estaba.
    fn start(&self, key: &str) -> bool {
        let mut shared = self.lock();
        if matches!(shared.jobs.get(key), Some(JobState::Running(_))) {
            return false;
        }
        shared.jobs.insert(key.to_owned(), JobState::Running(None));
        true
    }

    pub fn set_job_state(&self, key: &str, state: JobState) {
        self.lock().jobs.insert(key.to_owned(), state);
        self.ctx.request_repaint();
    }

    /// `(plugins instalados cambiaron, hay juegos homebrew nuevos, archivos descargados por plugins locales)`.
    pub fn take_changes(&self) -> (bool, bool, Vec<(String, PathBuf, Option<String>)>) {
        let mut shared = self.lock();
        (
            std::mem::take(&mut shared.installed_changed),
            std::mem::take(&mut shared.games_added),
            std::mem::take(&mut shared.local_downloads_added),
        )
    }
}

pub fn install_key(id: &str) -> String {
    format!("install:{id}")
}

pub fn game_key(target: &Path) -> String {
    format!("game:{}", target.display())
}

pub fn local_item_key(plugin_id: &str, item: &LocalResource) -> String {
    format!("local-dl:{plugin_id}:{}", item.url)
}

/// `homebrew/<plugin>/<sistema>/<fichero>`; el nombre sale de la URL, saneado.
pub fn game_target(root: &Path, plugin: &str, game: &CatalogGame) -> PathBuf {
    let raw = game.download.url.rsplit('/').next().unwrap_or("juego");
    let raw = raw.split(['?', '#']).next().unwrap_or(raw);
    let name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = name.trim_start_matches('.');
    root.join(plugin)
        .join(&game.system)
        .join(if name.is_empty() { "juego" } else { name })
}

fn build_local_command(plugin: &InstalledLocalPlugin) -> Command {
    let runner = &plugin.manifest.runner;
    let mut cmd = Command::new(&runner.command);
    cmd.args(&runner.args);
    if let Some(dir) = &runner.workdir {
        cmd.current_dir(dir);
    }
    cmd.env("PYTHONIOENCODING", "utf-8");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: evita parpadeo de consola al ejecutar el plugin en segundo plano.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn run_local_discover(
    plugin: &InstalledLocalPlugin,
    query: Option<&str>,
    system: Option<&str>,
    language: Option<&str>,
) -> Result<LocalDiscoverResponse, String> {
    let mut cmd = build_local_command(plugin);
    cmd.arg("discover");
    if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
        cmd.args(["--query", q]);
    }
    if let Some(s) = system.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.args(["--system", s]);
    }
    if let Some(l) = language.map(str::trim).filter(|l| !l.is_empty()) {
        cmd.args(["--lang", l]);
    }
    let output = cmd.output().map_err(|e| {
        format!(
            "no se pudo ejecutar {}: {e}",
            plugin.manifest.runner.command
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let detail = if stderr.is_empty() {
            format!("código {}", output.status)
        } else {
            stderr
        };
        return Err(detail);
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|_| "la salida del plugin no es UTF-8".to_owned())?;
    parse_discover_json(stdout.trim())
        .map_err(|e| format!("respuesta JSON inválida del plugin: {e}"))
}

fn run_local_add_source(
    plugin: &InstalledLocalPlugin,
    input: &LocalSourceInput,
) -> Result<(), String> {
    if input.id.trim().is_empty() || input.url.trim().is_empty() {
        return Err("indica al menos un nombre y una URL de catálogo".into());
    }
    if input.item_selector.trim().is_empty()
        || input.title_selector.trim().is_empty()
        || input.link_selector.trim().is_empty()
    {
        return Err("faltan selectores CSS obligatorios (tarjeta, título y enlace)".into());
    }
    let mut cmd = build_local_command(plugin);
    cmd.args([
        "add-source",
        "--id",
        input.id.trim(),
        "--url",
        input.url.trim(),
        "--item-selector",
        input.item_selector.trim(),
        "--title-selector",
        input.title_selector.trim(),
        "--link-selector",
        input.link_selector.trim(),
    ]);
    if !input.search_url.trim().is_empty() {
        cmd.args(["--search-url", input.search_url.trim()]);
    }
    if let Some(sys) = input.system.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--system", sys]);
    }
    if let Some(lang) = input.language.as_deref().filter(|l| !l.is_empty()) {
        cmd.args(["--lang", lang]);
    }
    if !input.detail_selector.trim().is_empty() {
        cmd.args(["--detail-selector", input.detail_selector.trim()]);
    }
    if !input.system_selector.trim().is_empty() {
        cmd.args(["--system-selector", input.system_selector.trim()]);
    }
    if !input.language_selector.trim().is_empty() {
        cmd.args(["--lang-selector", input.language_selector.trim()]);
    }
    let output = cmd.output().map_err(|e| {
        format!(
            "no se pudo ejecutar {}: {e}",
            plugin.manifest.runner.command
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("código {}", output.status)
        } else {
            stderr
        });
    }
    Ok(())
}

fn run_local_download(
    plugin: &InstalledLocalPlugin,
    item: &LocalResource,
    mut on_progress: impl FnMut(Option<f32>),
) -> Result<PathBuf, String> {
    let mut cmd = build_local_command(plugin);
    cmd.args([
        "download",
        "--source",
        &item.source_id,
        "--url",
        &item.url,
        "--title",
        &item.title,
    ]);
    if let Some(system) = item.system.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--system", system]);
    }
    if let Some(filename) = item.filename.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--filename", filename]);
    }
    if let Some(sha) = item.sha256.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["--sha256", sha]);
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("no se pudo iniciar el plugin: {e}"))?;
    let stdout = child.stdout.take().ok_or("sin stdout del plugin")?;
    let stderr = child.stderr.take();

    // Drenar stderr en paralelo para evitar bloqueos del buffer del pipe.
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut err) = stderr {
            let _ = err.read_to_string(&mut buf);
        }
        buf
    });

    let mut done_path: Option<PathBuf> = None;
    let mut last_error: Option<String> = None;
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match parse_stream_event(trimmed) {
            Ok(LocalStreamEvent::Progress {
                downloaded, total, ..
            }) => {
                let fraction = total
                    .filter(|t| *t > 0)
                    .map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0));
                on_progress(fraction);
            }
            Ok(LocalStreamEvent::Done { path }) => {
                done_path = Some(PathBuf::from(path));
            }
            Ok(LocalStreamEvent::Error { message }) => {
                last_error = Some(message);
            }
            Err(_) => {
                tracing::debug!(line = trimmed, "línea no JSON ignorada del plugin local");
            }
        }
    }

    let status = child
        .wait()
        .map_err(|e| format!("error esperando al plugin: {e}"))?;
    let stderr_text = stderr_handle.join().unwrap_or_default();

    if let Some(err) = last_error {
        return Err(err);
    }
    if !status.success() {
        let trimmed = stderr_text.trim();
        return Err(if trimmed.is_empty() {
            format!("el plugin salió con {status}")
        } else {
            trimmed.to_owned()
        });
    }
    done_path.ok_or_else(|| "el plugin terminó sin confirmar la ruta descargada".to_owned())
}

fn source_and_keys() -> (Option<Source>, Vec<TrustedKey>) {
    let mut keys: Vec<TrustedKey> = registry::OFFICIAL_KEYS.to_vec();
    let mut source = REGISTRY_URL.map(|base| Source::Http {
        base: base.trim_end_matches('/').to_owned(),
    });
    if cfg!(debug_assertions)
        && let (Ok(dir), Ok(key)) = (
            std::env::var("TITANYX_DEV_REGISTRY"),
            std::env::var("TITANYX_DEV_REGISTRY_KEY"),
        )
        && let Some((id, hex)) = key.split_once(':')
        && let Some(public_key) = unhex32(hex)
    {
        tracing::warn!(%dir, "usando un registro de plugins LOCAL (solo depuración)");
        keys.push(TrustedKey {
            id: Box::leak(id.to_owned().into_boxed_str()),
            public_key,
        });
        source = Some(Source::Dir(PathBuf::from(dir)));
    }
    (source, keys)
}

fn unhex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

struct Worker {
    shared: Arc<Mutex<Shared>>,
    store: Store,
    source: Option<Source>,
    keys: Vec<TrustedKey>,
    ctx: egui::Context,
}

impl Worker {
    fn update(&self, change: impl FnOnce(&mut Shared)) {
        change(&mut self.shared.lock().unwrap_or_else(|e| e.into_inner()));
        self.ctx.request_repaint();
    }

    async fn run(&self, client: &reqwest::Client, job: Job) {
        match job {
            Job::Refresh => {
                self.update(|s| s.index = IndexState::Loading);
                let result = self.load_index(client).await;
                let removed = match &result {
                    Ok(index) => self.store.remove_revoked(index),
                    Err(_) => Vec::new(),
                };
                if !removed.is_empty() {
                    tracing::warn!(
                        ?removed,
                        "plugins retirados por el registro y desinstalados"
                    );
                }
                self.update(|s| {
                    s.index = match result {
                        Ok(index) => IndexState::Ready(Arc::new(index)),
                        Err(error) => IndexState::Failed(error),
                    };
                    s.installed_changed |= !removed.is_empty();
                });
            }
            Job::Install(entry) => {
                let key = install_key(&entry.id);
                let result = self.install(client, &entry).await;
                self.update(|s| {
                    s.jobs.insert(
                        key,
                        result.map_or_else(JobState::Failed, |()| JobState::Done),
                    );
                    s.installed_changed = true;
                });
            }
            Job::DownloadGame {
                plugin,
                game,
                target,
            } => {
                let key = game_key(&target);
                let shared = self.shared.clone();
                let ctx = self.ctx.clone();
                let progress_key = key.clone();
                let result = titanyx_installer::download_verified(
                    client,
                    &game.download.url,
                    &target,
                    &game.download.sha256,
                    game.download.size.min(MAX_DOWNLOAD_BYTES),
                    move |progress| {
                        if let Progress::Downloading { done, total } = progress {
                            let fraction = total.filter(|t| *t > 0).map(|t| done as f32 / t as f32);
                            shared
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .jobs
                                .insert(progress_key.clone(), JobState::Running(fraction));
                            ctx.request_repaint();
                        }
                    },
                )
                .await;
                tracing::info!(%plugin, title = %game.title, ok = result.is_ok(), "descarga homebrew");
                self.update(|s| {
                    let ok = result.is_ok();
                    s.jobs.insert(
                        key,
                        result
                            .map_or_else(|e| JobState::Failed(e.to_string()), |()| JobState::Done),
                    );
                    s.games_added |= ok;
                });
            }
        }
    }

    async fn load_index(&self, client: &reqwest::Client) -> Result<RegistryIndex, String> {
        let index = self.fetch(client, "index.json", MAX_INDEX_BYTES).await?;
        let signature = self
            .fetch(client, "index.json.sig", MAX_SIGNATURE_BYTES)
            .await?;
        registry::verify_index(&index, &signature, &self.keys).map_err(|e| e.to_string())
    }

    async fn install(&self, client: &reqwest::Client, entry: &IndexEntry) -> Result<(), String> {
        let relative = self.relative_archive(entry)?;
        let bytes = self.fetch(client, &relative, MAX_MANIFEST_BYTES).await?;
        let current: semver::Version = env!("CARGO_PKG_VERSION")
            .parse()
            .map_err(|_| "versión propia inválida")?;
        self.store
            .install(entry, &bytes, &current)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// El índice va firmado, pero además solo se aceptan plugins alojados en
    /// el propio registro (`<base>/plugins/<fichero>.toml`).
    fn relative_archive(&self, entry: &IndexEntry) -> Result<String, String> {
        let file = entry
            .archive
            .rsplit_once("/plugins/")
            .map(|(_, f)| f)
            .filter(|f| !f.contains('/') && !f.contains("..") && f.ends_with(".toml"))
            .ok_or("ruta de plugin no válida en el índice")?;
        if let Some(Source::Http { base }) = &self.source
            && !entry.archive.starts_with(&format!("{base}/plugins/"))
        {
            return Err("el plugin no está alojado en el registro oficial".into());
        }
        Ok(format!("plugins/{file}"))
    }

    async fn fetch(
        &self,
        client: &reqwest::Client,
        relative: &str,
        max: usize,
    ) -> Result<Vec<u8>, String> {
        match &self.source {
            None => Err("registro no configurado".into()),
            Some(Source::Dir(dir)) => {
                let bytes = tokio::fs::read(dir.join(relative))
                    .await
                    .map_err(|e| format!("{relative}: {e}"))?;
                if bytes.len() > max {
                    Err(format!("{relative}: demasiado grande"))
                } else {
                    Ok(bytes)
                }
            }
            Some(Source::Http { base }) => {
                let response = client
                    .get(format!("{base}/{relative}"))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !response.status().is_success() {
                    return Err(format!(
                        "{relative}: el registro respondió {}",
                        response.status()
                    ));
                }
                let mut bytes = Vec::new();
                let mut body = response.bytes_stream();
                while let Some(chunk) = body.next().await {
                    bytes.extend_from_slice(&chunk.map_err(|e| e.to_string())?);
                    if bytes.len() > max {
                        return Err(format!("{relative}: demasiado grande"));
                    }
                }
                Ok(bytes)
            }
        }
    }
}
