//! Servicio en segundo plano de compatibilidad para PS3 (RPCS3) y PS4 (shadPS4).
//!
//! Consulta las fuentes oficiales de cada proyecto y guarda una caché local en
//! `data/compat_cache.json` para mostrar etiquetas rápidas sin retrasar la UI.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui;
use serde::{Deserialize, Serialize};
use titanyx_launcher::System;

const CACHE_TTL_SECS: i64 = 7 * 24 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompatTier {
    Playable,
    Ingame,
    MenusOrIntro,
    Broken,
    Unknown,
}

impl CompatTier {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Playable => "Jugable",
            Self::Ingame => "En juego",
            Self::MenusOrIntro => "Menús / Intro",
            Self::Broken => "No arranca",
            Self::Unknown => "Sin reporte",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatInfo {
    pub tier: CompatTier,
    pub checked_at: i64,
}

#[derive(Debug, Clone)]
pub struct CompatService {
    cache: Arc<Mutex<HashMap<String, CompatInfo>>>,
    pending: Arc<Mutex<HashSet<String>>>,
    tx: tokio::sync::mpsc::UnboundedSender<(System, String)>,
}

impl CompatService {
    pub fn spawn(cache_path: PathBuf, ctx: egui::Context) -> anyhow::Result<Self> {
        let initial: HashMap<String, CompatInfo> = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        let cache = Arc::new(Mutex::new(initial));
        let pending = Arc::new(Mutex::new(HashSet::new()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(System, String)>();

        let cache_w = Arc::clone(&cache);
        let pending_w = Arc::clone(&pending);
        std::thread::Builder::new()
            .name("compat-lookup".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                let Ok(client) = titanyx_installer::http_client() else {
                    return;
                };
                rt.block_on(async move {
                    while let Some((system, serial)) = rx.recv().await {
                        let key = cache_key(system, &serial);
                        let tier = lookup_remote(&client, system, &serial).await;
                        if let Some(tier) = tier {
                            let info = CompatInfo {
                                tier,
                                checked_at: unix_now(),
                            };
                            let snapshot = {
                                let mut guard = cache_w.lock().unwrap_or_else(|e| e.into_inner());
                                guard.insert(key.clone(), info);
                                guard.clone()
                            };
                            if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
                                let _ = std::fs::write(&cache_path, json);
                            }
                            ctx.request_repaint();
                        }
                        pending_w
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&key);
                        if system == System::Ps4 {
                            // Respetar cuota de búsqueda de GitHub API sin autenticar.
                            tokio::time::sleep(Duration::from_millis(1600)).await;
                        }
                    }
                });
            })?;

        Ok(Self { cache, pending, tx })
    }

    pub fn get(&self, system: System, serial: Option<&str>) -> Option<CompatInfo> {
        if !matches!(system, System::Ps3 | System::Ps4) {
            return None;
        }
        let clean = normalize_serial(serial?)?;
        let key = cache_key(system, &clean);
        let now = unix_now();
        {
            let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(info) = guard.get(&key) {
                if now - info.checked_at < CACHE_TTL_SECS {
                    return Some(info.clone());
                }
            }
        }
        let mut pend = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pend.insert(key) {
            let _ = self.tx.send((system, clean));
        }
        None
    }
}

fn cache_key(system: System, serial: &str) -> String {
    format!("{}:{serial}", system.id())
}

fn normalize_serial(raw: &str) -> Option<String> {
    let clean: String = raw
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    (clean.len() >= 9).then_some(clean)
}

async fn lookup_remote(
    client: &reqwest::Client,
    system: System,
    serial: &str,
) -> Option<CompatTier> {
    match system {
        System::Ps3 => lookup_rpcs3(client, serial).await,
        System::Ps4 => lookup_shadps4(client, serial).await,
        _ => None,
    }
}

async fn lookup_rpcs3(client: &reqwest::Client, serial: &str) -> Option<CompatTier> {
    let url = format!("https://rpcs3.net/compatibility?api=v1&g={serial}");
    let val: serde_json::Value = client.get(url).send().await.ok()?.json().await.ok()?;
    let results = val.get("results")?.as_object()?;
    let status = results
        .get(serial)
        .or_else(|| results.values().next())
        .and_then(|e| e.get("status"))
        .and_then(serde_json::Value::as_str)?;
    Some(match status.to_ascii_lowercase().as_str() {
        "playable" => CompatTier::Playable,
        "ingame" => CompatTier::Ingame,
        "intro" | "loadable" => CompatTier::MenusOrIntro,
        "nothing" => CompatTier::Broken,
        _ => CompatTier::Unknown,
    })
}

async fn lookup_shadps4(client: &reqwest::Client, serial: &str) -> Option<CompatTier> {
    let url = format!(
        "https://api.github.com/search/issues?q=repo:shadps4-compatibility/shadps4-game-compatibility+{serial}+in:title&per_page=3"
    );
    let val: serde_json::Value = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let items = val.get("items")?.as_array()?;
    let Some(first) = items.first() else {
        return Some(CompatTier::Unknown);
    };
    let labels = first.get("labels")?.as_array()?;
    for label in labels {
        let Some(name) = label.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower == "status-playable" {
            return Some(CompatTier::Playable);
        } else if lower == "status-ingame" {
            return Some(CompatTier::Ingame);
        } else if lower == "status-menus" || lower == "status-boots" {
            return Some(CompatTier::MenusOrIntro);
        } else if lower == "status-nothing" {
            return Some(CompatTier::Broken);
        }
    }
    Some(CompatTier::Unknown)
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
