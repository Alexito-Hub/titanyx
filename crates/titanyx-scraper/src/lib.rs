//! Scraper de **metadatos y carátulas** (no de ROMs).
//!
//! Presupuesto de memoria fijo, independiente del tamaño de la biblioteca:
//! - cola acotada (`mpsc` con capacidad N): si el productor va más rápido, espera;
//! - como mucho `max_concurrent` descargas a la vez (semáforo);
//! - las imágenes se escriben a disco en streaming, sin cargar el cuerpo entero;
//! - índice de `Named_Boxarts` cacheado por sistema para coincidencia exacta sin 404.

mod providers;

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, Semaphore, mpsc};

pub use providers::libretro_thumbnail_url;

#[derive(Debug, thiserror::Error)]
pub enum ScrapeError {
    #[error("HTTP: {0}")]
    Http(#[from] reqwest::Error),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("respuesta {0}")]
    Status(reqwest::StatusCode),
}

#[derive(Debug, Clone)]
pub struct ScrapeJob {
    pub game_id: i64,
    /// Nombre de sistema según libretro-thumbnails, p. ej. "Sony - PlayStation 2".
    pub system_db_name: String,
    /// Título limpio del juego.
    pub title: String,
}

#[derive(Debug)]
pub enum ScrapeOutcome {
    Found { game_id: i64, boxart: PathBuf },
    NotFound { game_id: i64 },
    Failed { game_id: i64, error: String },
}

#[derive(Debug, Clone)]
pub struct ScraperConfig {
    pub media_dir: PathBuf,
    pub queue_capacity: usize,
    pub max_concurrent: usize,
    pub requests_per_second: NonZeroU32,
    pub user_agent: String,
}

impl Default for ScraperConfig {
    fn default() -> Self {
        Self {
            media_dir: PathBuf::from("media"),
            queue_capacity: 64,
            max_concurrent: 3,
            requests_per_second: NonZeroU32::new(6).expect("6 > 0"),
            user_agent: concat!("Titanyx/", env!("CARGO_PKG_VERSION")).to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScraperHandle {
    jobs: mpsc::Sender<ScrapeJob>,
}

impl ScraperHandle {
    /// Espera si la cola está llena (backpressure en vez de crecer en RAM).
    pub async fn submit(&self, job: ScrapeJob) -> bool {
        self.jobs.send(job).await.is_ok()
    }
}

type TreeCache = Arc<Mutex<HashMap<String, Vec<String>>>>;

/// Arranca el servicio en el runtime actual. Devuelve el emisor de trabajos y
/// el receptor de resultados (que la UI drena cuando le conviene).
pub fn spawn(config: ScraperConfig) -> Result<(ScraperHandle, mpsc::Receiver<ScrapeOutcome>), ScrapeError> {
    let (job_tx, mut job_rx) = mpsc::channel::<ScrapeJob>(config.queue_capacity);
    let (out_tx, out_rx) = mpsc::channel::<ScrapeOutcome>(config.queue_capacity);

    let client = reqwest::Client::builder()
        .user_agent(&config.user_agent)
        .timeout(std::time::Duration::from_secs(20))
        .pool_max_idle_per_host(config.max_concurrent)
        .build()?;
    let limiter = Arc::new(RateLimiter::direct(Quota::per_second(config.requests_per_second)));
    let permits = Arc::new(Semaphore::new(config.max_concurrent));
    let media_dir = Arc::new(config.media_dir);
    let tree_cache: TreeCache = Arc::new(Mutex::new(HashMap::new()));

    tokio::spawn(async move {
        while let Some(job) = job_rx.recv().await {
            let Ok(permit) = permits.clone().acquire_owned().await else { break };
            let (client, limiter, media_dir, tree_cache, out_tx) = (
                client.clone(),
                limiter.clone(),
                media_dir.clone(),
                tree_cache.clone(),
                out_tx.clone(),
            );
            tokio::spawn(async move {
                let outcome = scrape_one(&client, &limiter, &media_dir, &tree_cache, &job).await;
                drop(permit);
                let _ = out_tx.send(outcome).await;
            });
        }
    });

    Ok((ScraperHandle { jobs: job_tx }, out_rx))
}

async fn scrape_one(
    client: &reqwest::Client,
    limiter: &DefaultDirectRateLimiter,
    media_dir: &Path,
    tree_cache: &TreeCache,
    job: &ScrapeJob,
) -> ScrapeOutcome {
    let game_id = job.game_id;
    let target = media_dir.join("boxart").join(format!("{game_id}.png"));
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        return ScrapeOutcome::Found { game_id, boxart: target };
    }

    // 1. Intentos directos rápidos en `raw.githubusercontent.com/libretro-thumbnails`.
    if !job.system_db_name.is_empty() {
        for cand in providers::direct_candidates(&job.title) {
            limiter.until_ready().await;
            let url = libretro_thumbnail_url(&job.system_db_name, "Named_Boxarts", &cand);
            match download_to(client, &url, &target).await {
                Ok(true) => return ScrapeOutcome::Found { game_id, boxart: target },
                Ok(false) => {}
                Err(error) => {
                    tracing::debug!(game_id, %error, "error puntual en intento directo de carátula");
                    break;
                }
            }
        }

        // 2. Coincidencia exacta/difusa contra el árbol completo de `Named_Boxarts` (cacheado 1 vez por consola).
        let entries = get_or_fetch_tree(client, limiter, tree_cache, &job.system_db_name).await;
        if let Some(exact_file) = providers::best_tree_match(&job.title, &entries) {
            limiter.until_ready().await;
            let url = providers::libretro_exact_file_url(&job.system_db_name, "Named_Boxarts", exact_file);
            if matches!(download_to(client, &url, &target).await, Ok(true)) {
                return ScrapeOutcome::Found { game_id, boxart: target };
            }
        }
    }

    // 3. Respaldo ligero para títulos recientes (p. ej. PS3/PS4 o variantes sin entrada en libretro-thumbnails).
    if let Some(icon_url) = fetch_fallback_cover_url(client, limiter, &job.title).await
        && matches!(download_to(client, &icon_url, &target).await, Ok(true))
    {
        return ScrapeOutcome::Found { game_id, boxart: target };
    }

    ScrapeOutcome::NotFound { game_id }
}

#[derive(Deserialize)]
struct GitTreeResponse {
    #[serde(default)]
    tree: Vec<GitTreeEntry>,
}

#[derive(Deserialize)]
struct GitTreeEntry {
    path: String,
}

async fn get_or_fetch_tree(
    client: &reqwest::Client,
    limiter: &DefaultDirectRateLimiter,
    cache: &TreeCache,
    system_db_name: &str,
) -> Vec<String> {
    {
        let guard = cache.lock().await;
        if let Some(entries) = guard.get(system_db_name) {
            return entries.clone();
        }
    }
    limiter.until_ready().await;
    let url = providers::libretro_tree_api_url(system_db_name, "Named_Boxarts");
    let fetched: Vec<String> = match client.get(&url).header("Accept", "application/vnd.github+json").send().await {
        Ok(resp) if resp.status().is_success() => resp
            .json::<GitTreeResponse>()
            .await
            .map(|r| r.tree.into_iter().map(|e| e.path).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut guard = cache.lock().await;
    guard.insert(system_db_name.to_owned(), fetched.clone());
    fetched
}

#[derive(Deserialize)]
struct SearchCoverItem {
    #[serde(default)]
    title: String,
    #[serde(default)]
    icon: String,
}

async fn fetch_fallback_cover_url(
    client: &reqwest::Client,
    limiter: &DefaultDirectRateLimiter,
    title: &str,
) -> Option<String> {
    let clean = providers::strip_tags(title);
    if clean.len() < 2 {
        return None;
    }
    limiter.until_ready().await;
    let url = format!(
        "https://romsfun.com/api/search?s={}",
        providers::encode_path_segment(&clean)
    );
    let resp = client.get(&url).header("Accept", "application/json").send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let items: Vec<SearchCoverItem> = resp.json().await.ok()?;
    let target_norm = providers::normalize_words(&clean);
    let best = items
        .into_iter()
        .filter(|it| it.icon.starts_with("http"))
        .find(|it| {
            let cand = providers::normalize_words(&providers::strip_tags(&it.title));
            cand == target_norm || cand.starts_with(&target_norm) || target_norm.starts_with(&cand)
        })?;
    Some(best.icon)
}

/// Descarga en streaming a un fichero temporal y lo renombra al terminar.
async fn download_to(client: &reqwest::Client, url: &str, target: &Path) -> Result<bool, ScrapeError> {
    let response = client.get(url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    if !response.status().is_success() {
        return Err(ScrapeError::Status(response.status()));
    }
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let partial = target.with_extension("part");
    let mut file = tokio::fs::File::create(&partial).await?;
    let mut body = response.bytes_stream();
    let mut written = 0usize;
    while let Some(chunk) = body.next().await {
        let data = chunk?;
        written += data.len();
        file.write_all(&data).await?;
    }
    file.flush().await?;
    drop(file);
    if written < 128 {
        let _ = tokio::fs::remove_file(&partial).await;
        return Ok(false);
    }
    tokio::fs::rename(&partial, target).await?;
    Ok(true)
}
