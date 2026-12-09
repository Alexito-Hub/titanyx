//! Scraper de **metadatos y carátulas** (no de ROMs).
//!
//! Presupuesto de memoria fijo, independiente del tamaño de la biblioteca:
//! - cola acotada (`mpsc` con capacidad N): si el productor va más rápido, espera;
//! - como mucho `max_concurrent` descargas a la vez (semáforo);
//! - las imágenes se escriben a disco en streaming, sin cargar el cuerpo entero;
//! - limitador de tasa por proveedor para respetar sus condiciones de uso.

mod providers;

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Semaphore, mpsc};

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
    /// Título canónico (de la DAT tras casar CRC/SHA-1).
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
            requests_per_second: NonZeroU32::new(4).expect("4 > 0"),
            user_agent: concat!("Auralix/", env!("CARGO_PKG_VERSION")).to_owned(),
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

/// Arranca el servicio en el runtime actual. Devuelve el emisor de trabajos y
/// el receptor de resultados (que la UI drena cuando le conviene).
pub fn spawn(config: ScraperConfig) -> Result<(ScraperHandle, mpsc::Receiver<ScrapeOutcome>), ScrapeError> {
    let (job_tx, mut job_rx) = mpsc::channel::<ScrapeJob>(config.queue_capacity);
    let (out_tx, out_rx) = mpsc::channel::<ScrapeOutcome>(config.queue_capacity);

    let client = reqwest::Client::builder()
        .user_agent(&config.user_agent)
        .pool_max_idle_per_host(config.max_concurrent)
        .build()?;
    let limiter = Arc::new(RateLimiter::direct(Quota::per_second(config.requests_per_second)));
    let permits = Arc::new(Semaphore::new(config.max_concurrent));
    let media_dir = Arc::new(config.media_dir);

    tokio::spawn(async move {
        while let Some(job) = job_rx.recv().await {
            let Ok(permit) = permits.clone().acquire_owned().await else { break };
            let (client, limiter, media_dir, out_tx) =
                (client.clone(), limiter.clone(), media_dir.clone(), out_tx.clone());
            tokio::spawn(async move {
                let outcome = scrape_one(&client, &limiter, &media_dir, &job).await;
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
    job: &ScrapeJob,
) -> ScrapeOutcome {
    let game_id = job.game_id;
    let target = media_dir.join("boxart").join(format!("{game_id}.png"));
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        return ScrapeOutcome::Found { game_id, boxart: target };
    }

    limiter.until_ready().await;
    let url = libretro_thumbnail_url(&job.system_db_name, "Named_Boxarts", &job.title);
    match download_to(client, &url, &target).await {
        Ok(true) => ScrapeOutcome::Found { game_id, boxart: target },
        Ok(false) => ScrapeOutcome::NotFound { game_id },
        Err(error) => ScrapeOutcome::Failed { game_id, error: error.to_string() },
    }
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
    while let Some(chunk) = body.next().await {
        file.write_all(&chunk?).await?;
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&partial, target).await?;
    Ok(true)
}
