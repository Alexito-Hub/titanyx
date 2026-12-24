//! Auto-actualizador desde GitHub Releases (`Alexito-Hub/titanyx`).
//!
//! Flujo silencioso y seguro:
//! 1. Comprueba `releases/latest` en segundo plano al abrir la app (y bajo demanda en Ajustes).
//! 2. Si hay una versión `semver` superior con instalador `Titanyx-Setup-*.exe`, muestra un aviso.
//! 3. Al pulsar «Actualizar», descarga el instalador en streaming a `%TEMP%\titanyx-update\`,
//!    verifica su SHA-256 contra `SHA256SUMS.txt` si está publicado, lanza el instalador
//!    Inno Setup en modo `/VERYSILENT` y pide cerrar la ventana para aplicar el reemplazo.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

pub const UPDATE_REPO: &str = "Alexito-Hub/titanyx";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub size: Option<u64>,
    pub sha256_url: Option<String>,
    pub html_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        version: String,
        done: u64,
        total: Option<u64>,
    },
    Installing {
        version: String,
    },
    Failed(String),
}

#[derive(Debug, Clone, Copy)]
enum Cmd {
    Check { manual: bool },
    Install,
}

#[derive(Debug, Clone)]
pub struct Updater {
    state: Arc<Mutex<UpdateState>>,
    last_release: Arc<Mutex<Option<ReleaseInfo>>>,
    close_requested: Arc<AtomicBool>,
    tx: tokio::sync::mpsc::UnboundedSender<Cmd>,
}

impl Updater {
    pub fn spawn(ctx: egui::Context) -> anyhow::Result<Self> {
        let state = Arc::new(Mutex::new(UpdateState::Idle));
        let last_release = Arc::new(Mutex::new(None));
        let close_requested = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();

        let state_w = Arc::clone(&state);
        let rel_w = Arc::clone(&last_release);
        let close_w = Arc::clone(&close_requested);
        let startup_tx = tx.clone();

        std::thread::Builder::new().name("updater".into()).spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
                return;
            };
            let Ok(client) = titanyx_installer::http_client() else {
                return;
            };
            rt.block_on(async move {
                // Espera breve al arrancar para no competir con el escáner ni la UI inicial.
                let boot_tx = startup_tx;
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    let _ = boot_tx.send(Cmd::Check { manual: false });
                });

                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        Cmd::Check { manual } => {
                            if manual {
                                set_state(&state_w, UpdateState::Checking, &ctx);
                            }
                            match fetch_latest_release(&client, CURRENT_VERSION).await {
                                Ok(Some(info)) => {
                                    *rel_w.lock().unwrap_or_else(|e| e.into_inner()) = Some(info.clone());
                                    set_state(&state_w, UpdateState::Available(info), &ctx);
                                }
                                Ok(None) => {
                                    *rel_w.lock().unwrap_or_else(|e| e.into_inner()) = None;
                                    set_state(&state_w, UpdateState::UpToDate, &ctx);
                                }
                                Err(err) => {
                                    if manual {
                                        set_state(&state_w, UpdateState::Failed(err), &ctx);
                                    } else {
                                        // En arranque automático (sin internet o sin releases publicadas todavía),
                                        // no mostrar banners de error.
                                        set_state(&state_w, UpdateState::UpToDate, &ctx);
                                    }
                                }
                            }
                        }
                        Cmd::Install => {
                            let release = rel_w.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            let Some(info) = release else {
                                set_state(
                                    &state_w,
                                    UpdateState::Failed("No hay ninguna actualización disponible para instalar.".to_owned()),
                                    &ctx,
                                );
                                continue;
                            };
                            match download_verify_and_run(&client, &info, &state_w, &ctx).await {
                                Ok(()) => {
                                    set_state(
                                        &state_w,
                                        UpdateState::Installing { version: info.version.clone() },
                                        &ctx,
                                    );
                                    close_w.store(true, Ordering::SeqCst);
                                    ctx.request_repaint();
                                }
                                Err(err) => {
                                    set_state(&state_w, UpdateState::Failed(err), &ctx);
                                }
                            }
                        }
                    }
                }
            });
        })?;

        Ok(Self {
            state,
            last_release,
            close_requested,
            tx,
        })
    }

    pub fn state(&self) -> UpdateState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn available_release(&self) -> Option<ReleaseInfo> {
        self.last_release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn check_now(&self) {
        let _ = self.tx.send(Cmd::Check { manual: true });
    }

    pub fn start_download_and_install(&self) {
        let _ = self.tx.send(Cmd::Install);
    }

    pub fn take_close_requested(&self) -> bool {
        self.close_requested.swap(false, Ordering::SeqCst)
    }
}

fn set_state(slot: &Arc<Mutex<UpdateState>>, next: UpdateState, ctx: &egui::Context) {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = next;
    ctx.request_repaint();
}

async fn fetch_latest_release(
    client: &reqwest::Client,
    current_version: &str,
) -> Result<Option<ReleaseInfo>, String> {
    let url = format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Sin conexión al buscar actualizaciones: {e}"))?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub devolvió HTTP {}", resp.status()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Error leyendo respuesta de GitHub: {e}"))?;
    parse_github_release(&body, current_version)
}

pub fn parse_github_release(
    json: &str,
    current_version: &str,
) -> Result<Option<ReleaseInfo>, String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("JSON de release inválido: {e}"))?;
    if v.get("draft").and_then(Value::as_bool).unwrap_or(false)
        || v.get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Ok(None);
    }
    let tag = v
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "La release no tiene tag_name".to_owned())?
        .trim()
        .to_owned();
    let version_str = tag.trim_start_matches(['v', 'V']).trim().to_owned();
    let remote = semver::Version::parse(&version_str)
        .map_err(|e| format!("Etiqueta de versión inválida ({tag}): {e}"))?;
    let current = semver::Version::parse(current_version.trim_start_matches(['v', 'V']))
        .map_err(|e| format!("Versión local inválida ({current_version}): {e}"))?;
    if remote <= current {
        return Ok(None);
    }

    let assets = v
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "La release aún no tiene archivos adjuntos.".to_owned())?;

    let mut chosen: Option<(String, String, Option<u64>)> = None;
    let mut sha256_url: Option<String> = None;

    for asset in assets {
        let Some(name) = asset.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = asset.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower == "sha256sums.txt" {
            sha256_url = Some(url.to_owned());
            continue;
        }
        let size = asset.get("size").and_then(Value::as_u64);
        if lower.starts_with("titanyx-setup-") && lower.ends_with(".exe") {
            chosen = Some((name.to_owned(), url.to_owned(), size));
        } else if chosen.is_none() && lower.ends_with(".exe") {
            chosen = Some((name.to_owned(), url.to_owned(), size));
        }
    }

    let (asset_name, download_url, size) = chosen.ok_or_else(|| {
        "La nueva release todavía no incluye el instalador .exe de Windows.".to_owned()
    })?;

    let notes = v
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let html_url = v
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();

    Ok(Some(ReleaseInfo {
        version: version_str,
        tag,
        notes,
        asset_name,
        download_url,
        size,
        sha256_url,
        html_url,
    }))
}

async fn download_verify_and_run(
    client: &reqwest::Client,
    info: &ReleaseInfo,
    state: &Arc<Mutex<UpdateState>>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let dir = std::env::temp_dir().join("titanyx-update");
    fs::create_dir_all(&dir).map_err(|e| format!("No se pudo preparar carpeta temporal: {e}"))?;

    let safe_name: String = info
        .asset_name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));

    let resp = client
        .get(&info.download_url)
        .send()
        .await
        .map_err(|e| format!("Error descargando actualización: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "No se pudo descargar el instalador (HTTP {})",
            resp.status()
        ));
    }
    let total = resp.content_length().or(info.size);
    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("No se pudo escribir archivo temporal: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut done: u64 = 0;
    let mut last_tick = Instant::now() - Duration::from_secs(1);

    set_state(
        state,
        UpdateState::Downloading {
            version: info.version.clone(),
            done: 0,
            total,
        },
        ctx,
    );

    while let Some(chunk) = stream.next().await {
        let data = chunk.map_err(|e| format!("Descarga interrumpida: {e}"))?;
        file.write_all(&data)
            .await
            .map_err(|e| format!("Error guardando instalador: {e}"))?;
        done += data.len() as u64;
        if last_tick.elapsed() >= Duration::from_millis(100) {
            set_state(
                state,
                UpdateState::Downloading {
                    version: info.version.clone(),
                    done,
                    total,
                },
                ctx,
            );
            last_tick = Instant::now();
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("Error finalizando instalador: {e}"))?;
    drop(file);

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("No se pudo preparar instalador descargado: {e}"))?;

    if let Some(sums_url) = &info.sha256_url {
        let sums_resp = client
            .get(sums_url)
            .send()
            .await
            .map_err(|e| format!("No se pudo verificar SHA-256: {e}"))?;
        if sums_resp.status().is_success() {
            let sums_text = sums_resp
                .text()
                .await
                .map_err(|e| format!("No se pudo leer SHA256SUMS.txt: {e}"))?;
            verify_sha256_from_sums(&sums_text, &info.asset_name, &final_path)?;
        }
    }

    spawn_silent_installer(&final_path)?;
    Ok(())
}

pub fn verify_sha256_from_sums(
    sums_text: &str,
    asset_name: &str,
    file_path: &Path,
) -> Result<(), String> {
    let expected = sums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim().to_ascii_lowercase();
        let name = parts.next()?.trim().trim_start_matches('*');
        if hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) && name == asset_name {
            Some(hash)
        } else {
            None
        }
    });

    let Some(expected_hex) = expected else {
        return Ok(());
    };

    let mut file = File::open(file_path)
        .map_err(|e| format!("No se pudo abrir el instalador para verificar hash: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Error leyendo instalador para SHA-256: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual_hex = to_hex_lower(&hasher.finalize());
    if actual_hex != expected_hex {
        let _ = fs::remove_file(file_path);
        return Err(
            "La verificación SHA-256 del instalador falló; actualización cancelada por seguridad."
                .to_owned(),
        );
    }
    Ok(())
}

fn spawn_silent_installer(installer_path: &Path) -> Result<(), String> {
    Command::new(installer_path)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
            "/RESTARTAPPLICATIONS",
            "/SP-",
        ])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("No se pudo iniciar el instalador: {e}"))
}

pub fn temp_installer_cleanup_dir() -> PathBuf {
    std::env::temp_dir().join("titanyx-update")
}

fn to_hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_selects_windows_installer() {
        let json = r#"{
            "tag_name": "v0.3.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/Alexito-Hub/titanyx/releases/tag/v0.3.0",
            "body": "Mejoras en mando y PS3",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "size": 92,
                    "browser_download_url": "https://example.test/SHA256SUMS.txt"
                },
                {
                    "name": "Titanyx-Setup-0.3.0.exe",
                    "size": 8100000,
                    "browser_download_url": "https://example.test/Titanyx-Setup-0.3.0.exe"
                }
            ]
        }"#;
        let info = parse_github_release(json, "0.2.0")
            .unwrap()
            .expect("debe detectar actualización");
        assert_eq!(info.version, "0.3.0");
        assert_eq!(info.asset_name, "Titanyx-Setup-0.3.0.exe");
        assert_eq!(
            info.sha256_url.as_deref(),
            Some("https://example.test/SHA256SUMS.txt")
        );

        assert!(parse_github_release(json, "0.3.0").unwrap().is_none());
        assert!(parse_github_release(json, "0.4.0").unwrap().is_none());

        let pre = json.replace("\"prerelease\": false", "\"prerelease\": true");
        assert!(parse_github_release(&pre, "0.1.0").unwrap().is_none());
    }

    #[test]
    fn verifies_and_rejects_sha256_sums() {
        let dir = std::env::temp_dir().join(format!("titanyx-upd-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Titanyx-Setup-0.3.0.exe");
        fs::write(&file, b"titanyx-binary").unwrap();

        let digest = to_hex_lower(&Sha256::digest(b"titanyx-binary"));
        let sums_ok = format!("{digest}  Titanyx-Setup-0.3.0.exe\n");
        verify_sha256_from_sums(&sums_ok, "Titanyx-Setup-0.3.0.exe", &file).unwrap();

        let sums_bad = "0000000000000000000000000000000000000000000000000000000000000000  Titanyx-Setup-0.3.0.exe\n";
        let err = verify_sha256_from_sums(sums_bad, "Titanyx-Setup-0.3.0.exe", &file).unwrap_err();
        assert!(err.contains("SHA-256"), "error recibido: {err}");
        assert!(!file.exists(), "si el hash falla, debe borrarse el binario");

        let _ = fs::remove_dir_all(&dir);
    }
}
