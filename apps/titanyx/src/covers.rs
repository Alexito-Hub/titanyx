//! Portada grande del juego elegido y lo que se deduce de ella: una versión
//! difuminada para la pantalla del fondo y sus dos colores más vivos, que
//! tiñen las luces de la escena. Vale para cualquier juego: no hay nada hecho
//! a mano. Se decodifica en un hilo y solo se guardan las últimas.

use std::collections::HashSet;
use std::num::NonZeroUsize;

use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Color32, ColorImage, TextureHandle};
use lru::LruCache;

const COVER_HEIGHT: u32 = 720;
const GLOW_WIDTH: u32 = 160;
const KEEP: usize = 5;

pub struct Art {
    pub cover: TextureHandle,
    pub glow: TextureHandle,
    /// Color dominante y su acompañante (separados en tono).
    pub lights: [Color32; 2],
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Art").finish_non_exhaustive()
    }
}

struct Decoded {
    cover: ColorImage,
    glow: ColorImage,
    lights: [Color32; 2],
}

pub struct CoverArt {
    ready: LruCache<String, Option<Art>>,
    pending: HashSet<String>,
    tx: Sender<(String, Option<Decoded>)>,
    rx: Receiver<(String, Option<Decoded>)>,
}

impl std::fmt::Debug for CoverArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoverArt").finish_non_exhaustive()
    }
}

impl CoverArt {
    pub fn new() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let keep = NonZeroUsize::new(KEEP).unwrap_or(NonZeroUsize::MIN);
        Self {
            ready: LruCache::new(keep),
            pending: HashSet::new(),
            tx,
            rx,
        }
    }

    pub fn clear(&mut self) {
        self.ready.clear();
    }

    pub fn is_pending(&self, path: &str) -> bool {
        self.pending.contains(path)
    }

    /// La portada, si ya está lista; si no, la pide y avisa al terminar.
    pub fn get(&mut self, ctx: &egui::Context, path: &str) -> Option<&Art> {
        while let Ok((path, decoded)) = self.rx.try_recv() {
            self.pending.remove(&path);
            let art = decoded.map(|d| Art {
                cover: ctx.load_texture("portada", d.cover, egui::TextureOptions::LINEAR),
                glow: ctx.load_texture("portada-fondo", d.glow, egui::TextureOptions::LINEAR),
                lights: d.lights,
            });
            self.ready.put(path, art);
        }
        if !self.ready.contains(path) && self.pending.insert(path.to_owned()) {
            let (tx, ctx, owned) = (self.tx.clone(), ctx.clone(), path.to_owned());
            let _ = std::thread::Builder::new()
                .name("portada".into())
                .spawn(move || {
                    let decoded = decode(&owned);
                    let _ = tx.send((owned, decoded));
                    ctx.request_repaint();
                });
        }
        self.ready.get(path)?.as_ref()
    }
}

fn decode(path: &str) -> Option<Decoded> {
    let image = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let height = image.height().clamp(1, COVER_HEIGHT);
    let cover = image
        .resize(u32::MAX, height, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let small = image.thumbnail(GLOW_WIDTH, GLOW_WIDTH * 2).to_rgb8();
    let lights = light_colors(small.pixels().map(|p| p.0));
    let glow = image::imageops::blur(&image::DynamicImage::ImageRgb8(small).to_rgba8(), 3.2);
    let to_egui = |img: &image::RgbaImage| {
        ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        )
    };
    Some(Decoded {
        cover: to_egui(&cover),
        glow: to_egui(&glow),
        lights,
    })
}

/// Los dos tonos con más presencia (pesan más los colores vivos). Una portada
/// gris no tiene tono: se ilumina en ámbar y azul en vez de en blanco.
pub fn light_colors(pixels: impl Iterator<Item = [u8; 3]>) -> [Color32; 2] {
    const BINS: usize = 24;
    let mut bins = [0.0f32; BINS];
    let mut count = 0.0f32;
    for [r, g, b] in pixels {
        let hsva = egui::ecolor::Hsva::from_srgb([r, g, b]);
        bins[((hsva.h * BINS as f32) as usize).min(BINS - 1)] += hsva.s * hsva.s * hsva.v;
        count += 1.0;
    }
    let smooth: Vec<f32> = (0..BINS)
        .map(|k| bins[k] + 0.5 * (bins[(k + 1) % BINS] + bins[(k + BINS - 1) % BINS]))
        .collect();
    let first = (0..BINS)
        .max_by(|&a, &b| smooth[a].total_cmp(&smooth[b]))
        .unwrap_or(0);
    if smooth[first] <= count * 0.004 {
        return [
            Color32::from_rgb(0xFF, 0x9A, 0x3D),
            Color32::from_rgb(0x3D, 0x8B, 0xFF),
        ];
    }
    let apart = |k: usize| k.abs_diff(first).min(BINS - k.abs_diff(first)) >= 4;
    let second = (0..BINS)
        .filter(|&k| apart(k) && smooth[k] > smooth[first] * 0.05)
        .max_by(|&a, &b| smooth[a].total_cmp(&smooth[b]))
        .unwrap_or((first + 3) % BINS);
    [first, second]
        .map(|k| egui::ecolor::Hsva::new((k as f32 + 0.5) / BINS as f32, 0.94, 1.0, 1.0).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lights_come_from_the_cover() {
        let cover =
            std::iter::repeat_n([230, 40, 20], 700).chain(std::iter::repeat_n([20, 60, 220], 300));
        let [a, b] = light_colors(cover);
        assert!(a.r() > 200 && a.b() < 90, "el dominante es el rojo: {a:?}");
        assert!(b.b() > 200 && b.r() < 90, "el segundo es el azul: {b:?}");
    }

    #[test]
    fn grey_or_empty_covers_never_give_white_light() {
        for pixels in [vec![[128, 128, 128]; 50], vec![]] {
            let [a, b] = light_colors(pixels.into_iter());
            assert_ne!(a, b);
            assert!(a.b() < 100);
        }
    }
}
