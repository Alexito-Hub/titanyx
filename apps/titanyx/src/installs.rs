//! Instalaciones en segundo plano (hilo `installs` con tokio `current_thread`).
//!
//! La UI pide un paquete y lee su estado cada frame; el hilo actualiza el
//! estado y despierta la UI como mucho ~10 veces por segundo.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use titanyx_installer::{InstallDirs, Package, Progress};

#[derive(Debug, Clone, PartialEq)]
pub enum InstallState {
    Queued,
    Running(Progress),
    Failed(String),
    Done(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Installs {
    states: Arc<Mutex<HashMap<Package, InstallState>>>,
    requests: tokio::sync::mpsc::UnboundedSender<Package>,
}

impl Installs {
    pub fn spawn(dirs: InstallDirs, ctx: egui::Context) -> anyhow::Result<Self> {
        dirs.clean_leftovers();
        let states: Arc<Mutex<HashMap<Package, InstallState>>> = Arc::default();
        let (requests, mut inbox) = tokio::sync::mpsc::unbounded_channel::<Package>();
        let worker_states = states.clone();
        std::thread::Builder::new()
            .name("installs".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => return tracing::error!(%error, "sin runtime para instalaciones"),
                };
                runtime.block_on(async move {
                    let client = match titanyx_installer::http_client() {
                        Ok(client) => client,
                        Err(error) => return tracing::error!(%error, "sin cliente HTTP"),
                    };
                    // Secuencial: una descarga a la vez usa poca RAM y no satura la red.
                    while let Some(package) = inbox.recv().await {
                        let set = |state: InstallState| {
                            worker_states
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .insert(package, state);
                        };
                        let mut last_repaint = Instant::now() - Duration::from_secs(1);
                        let result =
                            titanyx_installer::install(package, &dirs, &client, |progress| {
                                set(InstallState::Running(progress));
                                if last_repaint.elapsed() > Duration::from_millis(100) {
                                    ctx.request_repaint();
                                    last_repaint = Instant::now();
                                }
                            })
                            .await;
                        match result {
                            Ok(path) => {
                                tracing::info!(?package, path = %path.display(), "instalado");
                                set(InstallState::Done(path));
                            }
                            Err(error) => {
                                tracing::warn!(?package, %error, "instalación fallida");
                                set(InstallState::Failed(error.to_string()));
                            }
                        }
                        ctx.request_repaint();
                    }
                });
            })?;
        Ok(Self { states, requests })
    }

    /// Pide la instalación si no está ya en marcha.
    pub fn request(&self, package: Package) {
        let mut states = self.states.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(
            states.get(&package),
            Some(InstallState::Queued | InstallState::Running(_))
        ) {
            return;
        }
        states.insert(package, InstallState::Queued);
        let _ = self.requests.send(package);
    }

    pub fn state(&self, package: Package) -> Option<InstallState> {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&package)
            .cloned()
    }

    pub fn busy(&self) -> bool {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|s| matches!(s, InstallState::Queued | InstallState::Running(_)))
    }
}
