//! Hilo de fondo: un runtime tokio de un solo hilo (≈ unos cientos de KiB)
//! que alimenta al scraper por lotes desde SQLite y escribe los resultados.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use titanyx_launcher::System;
use titanyx_launcher::arcade::{ArcadeDatIndex, game_title};
use titanyx_library::Catalog;
use titanyx_scraper::{ScrapeJob, ScrapeOutcome, ScraperConfig};

/// Juegos leídos de SQLite por lote: la cola nunca contiene la biblioteca entera.
const BATCH: u32 = 32;

#[derive(Debug)]
pub struct Handle {
    paused: Arc<AtomicBool>,
    updates: Receiver<()>,
}

impl Handle {
    /// Se detiene el scraping mientras hay un juego abierto (CPU, red y RAM para el emulador).
    pub fn pause(&self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::Relaxed);
    }

    /// `true` si hubo carátulas nuevas desde la última llamada.
    pub fn drain_updates(&self) -> bool {
        self.updates.try_iter().count() > 0
    }
}

pub fn spawn(
    catalog_path: PathBuf,
    media_dir: PathBuf,
    system_dir: PathBuf,
    ctx: egui::Context,
) -> anyhow::Result<Handle> {
    let paused = Arc::new(AtomicBool::new(false));
    let (updates_tx, updates) = crossbeam_channel::bounded(1);
    let worker_paused = paused.clone();

    std::thread::Builder::new()
        .name("background".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime tokio");
            runtime.block_on(run(
                catalog_path,
                media_dir,
                system_dir,
                worker_paused,
                updates_tx,
                ctx,
            ));
        })?;

    Ok(Handle { paused, updates })
}

async fn run(
    catalog_path: PathBuf,
    media_dir: PathBuf,
    system_dir: PathBuf,
    paused: Arc<AtomicBool>,
    updates: Sender<()>,
    ctx: egui::Context,
) {
    // Conexión propia: SQLite en WAL permite lector (UI) + escritor (aquí).
    let catalog = match Catalog::open(&catalog_path) {
        Ok(catalog) => catalog,
        Err(error) => return tracing::error!(%error, "catálogo no disponible"),
    };
    let config = ScraperConfig {
        media_dir,
        ..Default::default()
    };
    let (scraper, mut outcomes) = match titanyx_scraper::spawn(config) {
        Ok(pair) => pair,
        Err(error) => return tracing::error!(%error, "scraper no disponible"),
    };

    loop {
        if paused.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let batch = catalog.pending_scrape(BATCH).unwrap_or_default();
        if batch.is_empty() {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        let pending = batch.len();
        // Los nombres de arcade solo se cargan si hay alguno que buscar.
        let dats = batch
            .iter()
            .any(|g| g.system == System::Arcade.id())
            .then(|| ArcadeDatIndex::load_or_build(&system_dir))
            .flatten();
        for game in batch {
            let clean_title = game_title(&game.title, &game.system, dats.as_ref());
            let job = ScrapeJob {
                game_id: game.id,
                system_db_name: System::from_id(&game.system)
                    .map_or("", System::thumbnails_db)
                    .to_owned(),
                title: clean_title,
                file_stem: titanyx_library::boxart_stem(game.id, &game.path),
            };
            if !scraper.submit(job).await {
                return;
            }
        }
        for _ in 0..pending {
            let Some(outcome) = outcomes.recv().await else {
                return;
            };
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let found = matches!(outcome, ScrapeOutcome::Found { .. });
            let result = match &outcome {
                ScrapeOutcome::Found { game_id, boxart } => {
                    catalog.mark_scraped(*game_id, boxart.to_str(), now)
                }
                ScrapeOutcome::NotFound { game_id } => catalog.mark_scraped(*game_id, None, now),
                ScrapeOutcome::Failed { game_id, error } => {
                    tracing::debug!(game_id, error, "reintento en la próxima sesión");
                    Ok(())
                }
            };
            if let Err(error) = result {
                tracing::warn!(%error, "no se pudo guardar el resultado");
            }
            if found {
                let _ = updates.try_send(());
                ctx.request_repaint();
            }
        }
        let _ = updates.try_send(());
        ctx.request_repaint();
    }
}
