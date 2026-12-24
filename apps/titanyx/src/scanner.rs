//! Hilo escáner de la biblioteca: recorre carpetas sin bloquear la UI.
//!
//! Tiene su propia conexión SQLite (WAL) y procesa las peticiones en orden.
//! La memoria no crece con el tamaño de la biblioteca: el recorrido es en
//! streaming y los resultados se escriben a disco por lotes.

use std::path::{Path, PathBuf};

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use titanyx_launcher::detect::SystemDetector;
use titanyx_library::{Catalog, ScanReport};

#[derive(Debug)]
enum Request {
    /// Reescanea todas las carpetas registradas.
    All,
    Folder(PathBuf),
}

#[derive(Debug)]
pub enum ScanEvent {
    Progress(ScanReport),
    Finished(ScanReport),
    Failed {
        folder: PathBuf,
        error: String,
    },
    /// No queda nada en cola.
    Idle,
}

#[derive(Debug)]
pub struct Handle {
    requests: Sender<Request>,
    events: Receiver<ScanEvent>,
}

impl Handle {
    pub fn scan_all(&self) {
        let _ = self.requests.send(Request::All);
    }

    pub fn scan_folder(&self, folder: &Path) {
        let _ = self.requests.send(Request::Folder(folder.to_path_buf()));
    }

    pub fn try_event(&self) -> Option<ScanEvent> {
        self.events.try_recv().ok()
    }
}

pub fn spawn(catalog_path: PathBuf, ctx: egui::Context) -> anyhow::Result<Handle> {
    let (requests, inbox) = crossbeam_channel::unbounded();
    let (outbox, events) = crossbeam_channel::bounded(64);
    std::thread::Builder::new()
        .name("library-scan".into())
        .spawn(move || run(&catalog_path, &inbox, &outbox, &ctx))?;
    Ok(Handle { requests, events })
}

fn run(
    catalog_path: &Path,
    inbox: &Receiver<Request>,
    outbox: &Sender<ScanEvent>,
    ctx: &egui::Context,
) {
    let mut catalog = match Catalog::open(catalog_path) {
        Ok(catalog) => catalog,
        Err(error) => return tracing::error!(%error, "escáner sin catálogo"),
    };
    let emit = |event: ScanEvent| {
        // Si la UI va retrasada se descarta progreso, nunca resultados.
        if matches!(event, ScanEvent::Progress(_)) {
            let _ = outbox.try_send(event);
        } else {
            let _ = outbox.send(event);
        }
        ctx.request_repaint();
    };

    while let Ok(request) = inbox.recv() {
        let folders = match request {
            Request::Folder(folder) => vec![folder],
            Request::All => catalog.folders().unwrap_or_default(),
        };
        for folder in folders {
            if !folder.is_dir() {
                emit(ScanEvent::Failed {
                    folder,
                    error: "la carpeta no existe o no está montada".into(),
                });
                continue;
            }
            match catalog.scan_folder(&folder, &SystemDetector, |report| {
                emit(ScanEvent::Progress(report.clone()))
            }) {
                Ok(report) => {
                    tracing::info!(
                        folder = %report.folder.display(),
                        juegos = report.games,
                        nuevos = report.added_or_changed,
                        quitados = report.removed,
                        "carpeta escaneada"
                    );
                    emit(ScanEvent::Finished(report));
                }
                Err(error) => emit(ScanEvent::Failed {
                    folder,
                    error: error.to_string(),
                }),
            }
        }
        if inbox.is_empty() {
            emit(ScanEvent::Idle);
        }
    }
}
