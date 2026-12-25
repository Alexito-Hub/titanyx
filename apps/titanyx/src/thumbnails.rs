//! Carátulas en GPU con LRU de tamaño fijo.
//! - `ThumbnailCache`: carátulas locales de la biblioteca (decodificadas desde disco,
//!   detectando formato real PNG/JPEG/WebP por cabecera).
//! - `RemoteThumbCache`: miniaturas remotas para la búsqueda/descarga de plugins, con
//!   caché en disco y descarga paralela en segundo plano sin bloquear la UI.

use std::collections::HashSet;
use std::io::Cursor;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use lru::LruCache;
use titanyx_library::GameEntry;
use tokio::sync::Semaphore;

const THUMB_HEIGHT: u32 = 256;
const REMOTE_THUMB_HEIGHT: u32 = 144;
const MAX_REMOTE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const REMOTE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct ThumbnailCache {
    textures: LruCache<i64, egui::TextureHandle>,
    /// Juegos cuyo fichero no se pudo decodificar: no reintentar cada frame.
    failed: LruCache<i64, ()>,
}

impl std::fmt::Debug for ThumbnailCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbnailCache")
            .field("textures", &self.textures.len())
            .finish()
    }
}

impl ThumbnailCache {
    pub fn new(capacity: usize) -> Self {
        let capacity = NonZeroUsize::new(capacity).unwrap_or(NonZeroUsize::MIN);
        Self {
            textures: LruCache::new(capacity),
            failed: LruCache::new(capacity),
        }
    }

    pub fn clear(&mut self) {
        self.textures.clear();
        self.failed.clear();
    }

    /// Proporción de una carátula ya cargada.
    pub fn aspect(&self, id: i64) -> Option<f32> {
        let size = self.textures.peek(&id)?.resolution_vec2();
        Some(size.x / size.y.max(1.0))
    }

    pub fn get(&mut self, ctx: &egui::Context, game: &GameEntry) -> Option<&egui::TextureHandle> {
        let path = game.boxart.as_deref()?;
        if self.failed.contains(&game.id) {
            return None;
        }
        if !self.textures.contains(&game.id) {
            match load_from_path(path, THUMB_HEIGHT) {
                Some(image) => {
                    let handle =
                        ctx.load_texture(format!("boxart-{}", game.id), image, Default::default());
                    self.textures.put(game.id, handle);
                }
                None => {
                    self.failed.put(game.id, ());
                    return None;
                }
            }
        }
        self.textures.get(&game.id)
    }
}

pub struct RemoteThumbCache {
    textures: LruCache<String, egui::TextureHandle>,
    failed: LruCache<String, ()>,
    in_flight: HashSet<String>,
    req_tx: Sender<String>,
    res_rx: Receiver<(String, Option<egui::ColorImage>)>,
}

impl std::fmt::Debug for RemoteThumbCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteThumbCache")
            .field("textures", &self.textures.len())
            .field("in_flight", &self.in_flight.len())
            .finish()
    }
}

impl RemoteThumbCache {
    pub fn new(cache_dir: PathBuf, ctx: egui::Context) -> Self {
        let capacity = NonZeroUsize::new(160).unwrap_or(NonZeroUsize::MIN);
        let failed_cap = NonZeroUsize::new(256).unwrap_or(NonZeroUsize::MIN);
        let (req_tx, req_rx) = crossbeam_channel::bounded::<String>(128);
        let (res_tx, res_rx) = crossbeam_channel::unbounded::<(String, Option<egui::ColorImage>)>();

        let _ = std::thread::Builder::new()
            .name("remote-thumbs".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(run_remote_worker(cache_dir, req_rx, res_tx, ctx));
            });

        Self {
            textures: LruCache::new(capacity),
            failed: LruCache::new(failed_cap),
            in_flight: HashSet::new(),
            req_tx,
            res_rx,
        }
    }

    pub fn get(&mut self, ctx: &egui::Context, url: &str) -> Option<&egui::TextureHandle> {
        while let Ok((done_url, maybe_img)) = self.res_rx.try_recv() {
            self.in_flight.remove(&done_url);
            match maybe_img {
                Some(img) => {
                    let key = format!("rthumb-{:016x}", fnv64(&done_url));
                    let handle = ctx.load_texture(key, img, Default::default());
                    self.textures.put(done_url, handle);
                }
                None => {
                    self.failed.put(done_url, ());
                }
            }
        }

        if self.textures.contains(url) {
            return self.textures.get(url);
        }
        if self.failed.contains(url) {
            return None;
        }
        if !self.in_flight.contains(url) {
            if self.req_tx.try_send(url.to_owned()).is_ok() {
                self.in_flight.insert(url.to_owned());
            }
        }
        None
    }
}

async fn run_remote_worker(
    cache_dir: PathBuf,
    req_rx: Receiver<String>,
    res_tx: Sender<(String, Option<egui::ColorImage>)>,
    ctx: egui::Context,
) {
    let _ = tokio::fs::create_dir_all(&cache_dir).await;
    let Ok(client) = reqwest::Client::builder()
        .user_agent(REMOTE_USER_AGENT)
        .timeout(Duration::from_secs(12))
        .pool_max_idle_per_host(6)
        .build()
    else {
        return;
    };
    let permits = Arc::new(Semaphore::new(6));
    let cache_dir = Arc::new(cache_dir);

    let (async_tx, mut async_rx) = tokio::sync::mpsc::channel::<String>(128);
    std::thread::spawn(move || {
        while let Ok(url) = req_rx.recv() {
            if async_tx.blocking_send(url).is_err() {
                break;
            }
        }
    });

    while let Some(url) = async_rx.recv().await {
        let Ok(permit) = permits.clone().acquire_owned().await else {
            break;
        };
        let (client, cache_dir, res_tx, ctx) = (
            client.clone(),
            cache_dir.clone(),
            res_tx.clone(),
            ctx.clone(),
        );
        tokio::spawn(async move {
            let img = fetch_or_load_remote(&client, &cache_dir, &url).await;
            drop(permit);
            let _ = res_tx.send((url, img));
            ctx.request_repaint();
        });
    }
}

async fn fetch_or_load_remote(
    client: &reqwest::Client,
    cache_dir: &Path,
    url: &str,
) -> Option<egui::ColorImage> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    let cache_path = cache_dir.join(format!("{:016x}.img", fnv64(url)));
    if let Ok(bytes) = tokio::fs::read(&cache_path).await
        && bytes.len() >= 128
        && let Some(img) = decode_bytes(&bytes, REMOTE_THUMB_HEIGHT)
    {
        return Some(img);
    }

    let mut req = client
        .get(url)
        .header("Accept", "image/avif,image/webp,image/png,image/jpeg,*/*");
    if let Ok(parsed) = url::Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        req = req.header("Referer", format!("{}://{host}/", parsed.scheme()));
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        && (ct.starts_with("text/") || ct.contains("html"))
    {
        return None;
    }
    if resp
        .content_length()
        .is_some_and(|n| n as usize > MAX_REMOTE_IMAGE_BYTES)
    {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() < 128 || bytes.len() > MAX_REMOTE_IMAGE_BYTES {
        return None;
    }
    let img = decode_bytes(&bytes, REMOTE_THUMB_HEIGHT)?;
    let tmp = cache_path.with_extension("part");
    if tokio::fs::write(&tmp, &bytes).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, &cache_path).await;
    }
    Some(img)
}

fn load_from_path(path: &str, max_height: u32) -> Option<egui::ColorImage> {
    let reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let image = reader.decode().ok()?;
    Some(to_color_image(image, max_height))
}

fn decode_bytes(bytes: &[u8], max_height: u32) -> Option<egui::ColorImage> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let image = reader.decode().ok()?;
    Some(to_color_image(image, max_height))
}

fn to_color_image(image: image::DynamicImage, max_height: u32) -> egui::ColorImage {
    let h = image.height().max(1);
    let target_h = h.min(max_height);
    let target_w = ((u64::from(image.width()) * u64::from(target_h)) / u64::from(h)).max(1) as u32;
    let rgba = image.thumbnail(target_w, target_h).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
}

fn fnv64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}
