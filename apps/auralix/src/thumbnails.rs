//! Carátulas en GPU con LRU de tamaño fijo. Se decodifica a 128 px de alto:
//! 96 entradas de ~190×256 px ≈ 96 × 190 × 256 × 4 B ≈ 18 MiB de VRAM en el peor caso.

use std::num::NonZeroUsize;

use auralix_library::GameEntry;
use eframe::egui;
use lru::LruCache;

const THUMB_HEIGHT: u32 = 256;

pub struct ThumbnailCache {
    textures: LruCache<i64, egui::TextureHandle>,
    /// Juegos cuyo fichero no se pudo decodificar: no reintentar cada frame.
    failed: LruCache<i64, ()>,
}

impl std::fmt::Debug for ThumbnailCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbnailCache").field("textures", &self.textures.len()).finish()
    }
}

impl ThumbnailCache {
    pub fn new(capacity: usize) -> Self {
        let capacity = NonZeroUsize::new(capacity).unwrap_or(NonZeroUsize::MIN);
        Self { textures: LruCache::new(capacity), failed: LruCache::new(capacity) }
    }

    pub fn clear(&mut self) {
        self.textures.clear();
    }

    pub fn get(&mut self, ctx: &egui::Context, game: &GameEntry) -> Option<&egui::TextureHandle> {
        let path = game.boxart.as_deref()?;
        if self.failed.contains(&game.id) {
            return None;
        }
        if !self.textures.contains(&game.id) {
            // TODO: decodificar en un hilo aparte si se nota en el scroll.
            match load(path) {
                Some(image) => {
                    let handle = ctx.load_texture(format!("boxart-{}", game.id), image, Default::default());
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

fn load(path: &str) -> Option<egui::ColorImage> {
    let image = image::open(path).ok()?;
    let width = image.width() * THUMB_HEIGHT / image.height().max(1);
    let rgba = image.thumbnail(width, THUMB_HEIGHT).to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
