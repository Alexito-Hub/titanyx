//! Servicio de plugins (hilo `plugins`, tokio `current_thread`):
//! lee el índice firmado del registro, instala plugins verificados y
//! descarga juegos de catálogos homebrew.
//!
//! Si `REGISTRY_URL` u `OFFICIAL_KEYS` estuvieran vacíos, la pantalla
//! mostraría «no disponible».
//! En builds de depuración se puede apuntar a un registro local firmado:
//!   AURALIX_DEV_REGISTRY=<carpeta con index.json, index.json.sig y plugins/>
//!   AURALIX_DEV_REGISTRY_KEY=<id-clave>:<64 hex de la clave pública>

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use auralix_installer::Progress;
use auralix_plugins::registry::{self, IndexEntry, RegistryIndex, TrustedKey};
use auralix_plugins::store::{MAX_MANIFEST_BYTES, Store};
use auralix_plugins::{CatalogGame, MAX_DOWNLOAD_BYTES};
use eframe::egui;
use futures_util::StreamExt;

/// URL del registro oficial (Worker de Cloudflare delante del bucket R2).
const REGISTRY_URL: Option<&str> = Some("https://auralix-plugins-registry.alessandrovillogas02.workers.dev");
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone)]
enum Source {
    Http { base: String },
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
pub enum JobState {
    Running(Option<f32>),
    Failed(String),
    Done,
}

#[derive(Debug)]
enum Job {
    Refresh,
    Install(IndexEntry),
    DownloadGame { plugin: String, game: CatalogGame, target: PathBuf },
}

#[derive(Debug)]
struct Shared {
    index: IndexState,
    /// Clave: `install:<id>` o `game:<ruta destino>`.
    jobs: HashMap<String, JobState>,
    /// Se activa cuando cambian los plugins instalados o hay juegos nuevos.
    installed_changed: bool,
    games_added: bool,
}

#[derive(Debug, Clone)]
pub struct PluginService {
    shared: Arc<Mutex<Shared>>,
    jobs: tokio::sync::mpsc::UnboundedSender<Job>,
    pub store: Store,
    pub homebrew_root: PathBuf,
}

impl PluginService {
    pub fn spawn(store: Store, homebrew_root: PathBuf, ctx: egui::Context) -> anyhow::Result<Self> {
        let (source, keys) = source_and_keys();
        let configured = source.is_some() && !keys.is_empty();
        let shared = Arc::new(Mutex::new(Shared {
            index: if configured { IndexState::Loading } else { IndexState::NotConfigured },
            jobs: HashMap::new(),
            installed_changed: false,
            games_added: false,
        }));
        let (jobs, mut inbox) = tokio::sync::mpsc::unbounded_channel::<Job>();
        let worker = Worker { shared: shared.clone(), store: store.clone(), source, keys, ctx };
        std::thread::Builder::new().name("plugins".into()).spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
                return tracing::error!("sin runtime para plugins");
            };
            runtime.block_on(async move {
                let Ok(client) = auralix_installer::http_client() else { return };
                while let Some(job) = inbox.recv().await {
                    worker.run(&client, job).await;
                }
            });
        })?;
        let service = Self { shared, jobs, store, homebrew_root };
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
            let _ = self.jobs.send(Job::DownloadGame { plugin: plugin.to_owned(), game, target });
        }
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

    /// `(plugins instalados cambiaron, hay juegos homebrew nuevos)` desde la última llamada.
    pub fn take_changes(&self) -> (bool, bool) {
        let mut shared = self.lock();
        (std::mem::take(&mut shared.installed_changed), std::mem::take(&mut shared.games_added))
    }
}

pub fn install_key(id: &str) -> String {
    format!("install:{id}")
}

pub fn game_key(target: &Path) -> String {
    format!("game:{}", target.display())
}

/// `homebrew/<plugin>/<sistema>/<fichero>`; el nombre sale de la URL, saneado.
pub fn game_target(root: &Path, plugin: &str, game: &CatalogGame) -> PathBuf {
    let raw = game.download.url.rsplit('/').next().unwrap_or("juego");
    let raw = raw.split(['?', '#']).next().unwrap_or(raw);
    let name: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') { c } else { '_' })
        .collect();
    let name = name.trim_start_matches('.');
    root.join(plugin).join(&game.system).join(if name.is_empty() { "juego" } else { name })
}

fn source_and_keys() -> (Option<Source>, Vec<TrustedKey>) {
    let mut keys: Vec<TrustedKey> = registry::OFFICIAL_KEYS.to_vec();
    let mut source = REGISTRY_URL.map(|base| Source::Http { base: base.trim_end_matches('/').to_owned() });
    if cfg!(debug_assertions)
        && let (Ok(dir), Ok(key)) = (std::env::var("AURALIX_DEV_REGISTRY"), std::env::var("AURALIX_DEV_REGISTRY_KEY"))
        && let Some((id, hex)) = key.split_once(':')
        && let Some(public_key) = unhex32(hex)
    {
        tracing::warn!(%dir, "usando un registro de plugins LOCAL (solo depuración)");
        keys.push(TrustedKey { id: Box::leak(id.to_owned().into_boxed_str()), public_key });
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
                    tracing::warn!(?removed, "plugins retirados por el registro y desinstalados");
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
                    s.jobs.insert(key, result.map_or_else(JobState::Failed, |()| JobState::Done));
                    s.installed_changed = true;
                });
            }
            Job::DownloadGame { plugin, game, target } => {
                let key = game_key(&target);
                let shared = self.shared.clone();
                let ctx = self.ctx.clone();
                let progress_key = key.clone();
                let result = auralix_installer::download_verified(
                    client,
                    &game.download.url,
                    &target,
                    &game.download.sha256,
                    game.download.size.min(MAX_DOWNLOAD_BYTES),
                    move |progress| {
                        if let Progress::Downloading { done, total } = progress {
                            let fraction = total.filter(|t| *t > 0).map(|t| done as f32 / t as f32);
                            shared.lock().unwrap_or_else(|e| e.into_inner()).jobs.insert(progress_key.clone(), JobState::Running(fraction));
                            ctx.request_repaint();
                        }
                    },
                )
                .await;
                tracing::info!(%plugin, title = %game.title, ok = result.is_ok(), "descarga homebrew");
                self.update(|s| {
                    let ok = result.is_ok();
                    s.jobs.insert(key, result.map_or_else(|e| JobState::Failed(e.to_string()), |()| JobState::Done));
                    s.games_added |= ok;
                });
            }
        }
    }

    async fn load_index(&self, client: &reqwest::Client) -> Result<RegistryIndex, String> {
        let index = self.fetch(client, "index.json", MAX_INDEX_BYTES).await?;
        let signature = self.fetch(client, "index.json.sig", MAX_SIGNATURE_BYTES).await?;
        registry::verify_index(&index, &signature, &self.keys).map_err(|e| e.to_string())
    }

    async fn install(&self, client: &reqwest::Client, entry: &IndexEntry) -> Result<(), String> {
        let relative = self.relative_archive(entry)?;
        let bytes = self.fetch(client, &relative, MAX_MANIFEST_BYTES).await?;
        let current: semver::Version = env!("CARGO_PKG_VERSION").parse().map_err(|_| "versión propia inválida")?;
        self.store.install(entry, &bytes, &current).map(|_| ()).map_err(|e| e.to_string())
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

    async fn fetch(&self, client: &reqwest::Client, relative: &str, max: usize) -> Result<Vec<u8>, String> {
        match &self.source {
            None => Err("registro no configurado".into()),
            Some(Source::Dir(dir)) => {
                let bytes = tokio::fs::read(dir.join(relative)).await.map_err(|e| format!("{relative}: {e}"))?;
                if bytes.len() > max { Err(format!("{relative}: demasiado grande")) } else { Ok(bytes) }
            }
            Some(Source::Http { base }) => {
                let response = client.get(format!("{base}/{relative}")).send().await.map_err(|e| e.to_string())?;
                if !response.status().is_success() {
                    return Err(format!("{relative}: el registro respondió {}", response.status()));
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
