//! Escenas 3D de la interfaz. Los decorados (cuarto, garaje, luces) son
//! imágenes propias renderizadas (`assets/scenes`, con sus fuentes en `src/`);
//! la caja del juego se proyecta en vivo con la misma cámara del render.

use std::collections::HashSet;
use std::num::NonZeroUsize;

use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{
    self, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Shape, TextureHandle, TextureId,
    Vec2, epaint::Vertex,
};
use lru::LruCache;
use titanyx_launcher::System;

use super::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Backdrop {
    Room,
    Console(System),
    /// Luz del horizonte y luz de la plataforma, en gris: se tiñen al pintar.
    LightA,
    LightB,
}

impl Backdrop {
    fn bytes(self) -> &'static [u8] {
        macro_rules! scene {
            ($name:literal) => {
                include_bytes!(concat!("../../../../assets/scenes/", $name, ".webp"))
            };
        }
        match self {
            Backdrop::Room => scene!("cuarto"),
            Backdrop::LightA => scene!("luz_a"),
            Backdrop::LightB => scene!("luz_b"),
            Backdrop::Console(system) => match system {
                System::Arcade => scene!("arcade"),
                System::Nes => scene!("nes"),
                System::Snes => scene!("snes"),
                System::GameBoyAdvance => scene!("gba"),
                System::Ps1 => scene!("ps1"),
                System::Ps2 => scene!("ps2"),
                System::GameCube => scene!("gamecube"),
                System::Wii => scene!("wii"),
                System::Ps3 => scene!("ps3"),
                System::Ps4 => scene!("ps4"),
            },
        }
    }
}

/// Color de la luz de cada consola en el garaje (el mismo de su render).
pub fn system_light(system: System) -> Color32 {
    let [r, g, b] = match system {
        System::Arcade => [0xFF, 0x5A, 0x4D],
        System::Nes => [0xFF, 0x5C, 0x7C],
        System::Snes => [0xC7, 0x9B, 0xFF],
        System::GameBoyAdvance => [0x9A, 0xA4, 0xFF],
        System::Ps1 => [0xFF, 0x8A, 0x3D],
        System::Ps2 => [0x4F, 0xD8, 0xFF],
        System::GameCube => [0x3D, 0xF0, 0xA0],
        System::Wii => [0x7A, 0xDC, 0xFF],
        System::Ps3 => [0xFF, 0x6A, 0x98],
        System::Ps4 => [0x7F, 0xB4, 0xFF],
    };
    Color32::from_rgb(r, g, b)
}

/// Siluetas de los objetos del cuarto: qué hay bajo el ratón y qué se ilumina.
pub struct RoomMap {
    ids: image::GrayImage,
}

impl std::fmt::Debug for RoomMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomMap").finish_non_exhaustive()
    }
}

impl RoomMap {
    pub fn load() -> Self {
        let png = include_bytes!("../../../../assets/scenes/cuarto-objetos.png");
        let ids = image::load_from_memory(png)
            .map_or_else(|_| image::GrayImage::new(2, 1), |i| i.to_luma8());
        Self { ids }
    }

    /// Número del objeto (1–8) en ese punto del decorado, en proporción 0–1.
    pub fn object_at(&self, at: Vec2) -> Option<u8> {
        let (w, h) = self.ids.dimensions();
        if !(0.0..1.0).contains(&at.x) || !(0.0..1.0).contains(&at.y) {
            return None;
        }
        // Un poco de margen: el mando o la lámpara son pequeños.
        const REACH: i64 = 9;
        let center = ((at.x * w as f32) as i64, (at.y * h as f32) as i64);
        let near = [(0, 0), (REACH, 0), (-REACH, 0), (0, REACH), (0, -REACH)];
        near.into_iter()
            .map(|(dx, dy)| (center.0 + dx, center.1 + dy))
            .filter(|&(x, y)| x >= 0 && y >= 0 && x < i64::from(w) && y < i64::from(h))
            .map(|(x, y)| self.ids.get_pixel(x as u32, y as u32).0[0] / 25)
            .find(|&id| id != 0)
    }

    /// Luz de un objeto: contorno nítido, halo alrededor y brillo dentro.
    /// Devuelve la imagen y su sitio en el decorado (0–1).
    pub fn highlight(&self, object: u8) -> Option<(ColorImage, Rect)> {
        const PAD: u32 = 26;
        let (w, h) = self.ids.dimensions();
        let inside = |x: u32, y: u32| self.ids.get_pixel(x, y).0[0] / 25 == object;
        let mut bounds: Option<[u32; 4]> = None;
        for (x, y) in (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| inside(x, y))
        {
            let b = bounds.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        let [x0, y0, x1, y1] = bounds?;
        let (x0, y0) = (x0.saturating_sub(PAD), y0.saturating_sub(PAD));
        let (x1, y1) = ((x1 + PAD).min(w - 1), (y1 + PAD).min(h - 1));
        let mask = image::GrayImage::from_fn(x1 - x0 + 1, y1 - y0 + 1, |x, y| {
            image::Luma([if inside(x0 + x, y0 + y) { 255 } else { 0 }])
        });
        let near = image::imageops::blur(&mask, 1.5);
        let wide = image::imageops::blur(&mask, 9.0);
        let pixels = mask
            .pixels()
            .zip(near.pixels())
            .zip(wide.pixels())
            .map(|((m, n), g)| {
                let [m, n, g] = [m.0[0], n.0[0], g.0[0]].map(|v| f32::from(v) / 255.0);
                let edge = (4.0 * n * (1.0 - n)).clamp(0.0, 1.0).powf(1.5);
                let light = edge.max((1.0 - m) * g * 0.75).max(m * 0.13);
                Color32::from_gray((light * 255.0) as u8)
            });
        let size = [mask.width() as usize, mask.height() as usize];
        let image = ColorImage::new(size, pixels.collect());
        let at = |x: u32, y: u32| Pos2::new(x as f32 / w as f32, y as f32 / h as f32);
        Some((image, Rect::from_min_max(at(x0, y0), at(x1 + 1, y1 + 1))))
    }
}

/// Cuadro de texto de juego, con el texto escribiéndose. `typed`: letras ya
/// escritas. Sale del punto `anchor`, hacia el lado donde quepa.
pub fn speech(
    painter: &Painter,
    area: Rect,
    object: Rect,
    title: &str,
    body: &str,
    typed: usize,
    light: Color32,
) {
    const WIDTH: f32 = 290.0;
    const PAD: f32 = 18.0;
    let ink = theme::text();
    let title_font = theme::poster(30.0);
    let body_font = FontId::monospace(14.5);
    // El tamaño se calcula con el texto entero: el cuadro no crece al escribir.
    let full = painter.layout(body.to_owned(), body_font.clone(), ink, WIDTH - PAD * 2.0);
    let size = Vec2::new(WIDTH, PAD * 2.0 + 38.0 + full.size().y);
    let gap = 34.0;
    let right = object.right() + gap + size.x <= area.right() - 12.0;
    let x = if right {
        object.right() + gap
    } else {
        object.left() - gap - size.x
    };
    let y =
        (object.center().y - size.y * 0.4).clamp(area.top() + 8.0, area.bottom() - size.y - 56.0);
    let rect = Rect::from_min_size(Pos2::new(x.max(area.left() + 12.0), y), size);

    // Línea del objeto al cuadro.
    let from = Pos2::new(
        if right { object.right() } else { object.left() },
        object.center().y,
    );
    let to = Pos2::new(
        if right { rect.left() } else { rect.right() },
        from.y.clamp(rect.top() + 14.0, rect.bottom() - 14.0),
    );
    painter.line_segment([from, to], egui::Stroke::new(2.0, light));
    painter.rect_filled(Rect::from_center_size(from, Vec2::splat(8.0)), 0, light);

    painter.rect_filled(
        rect.translate(Vec2::splat(6.0)),
        0,
        Color32::from_black_alpha(130),
    );
    painter.rect_filled(rect, 0, Color32::from_rgba_unmultiplied(12, 7, 26, 244));
    painter.rect_stroke(
        rect,
        0,
        egui::Stroke::new(2.0, ink),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        rect.shrink(5.0),
        0,
        egui::Stroke::new(1.0, light.gamma_multiply(0.7)),
        egui::StrokeKind::Inside,
    );

    let title_len = title.chars().count();
    let shown: String = title.chars().take(typed).collect();
    let origin = rect.min + Vec2::splat(PAD);
    painter.text(origin, egui::Align2::LEFT_TOP, shown, title_font, light);
    let written = typed.saturating_sub(title_len);
    let done = written >= body.chars().count();
    // Lo que falta va transparente: así las líneas no saltan al partirse.
    let split = body
        .char_indices()
        .nth(written)
        .map_or(body.len(), |(i, _)| i);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = WIDTH - PAD * 2.0;
    job.append(
        &body[..split],
        0.0,
        egui::TextFormat::simple(body_font.clone(), ink),
    );
    job.append(
        &body[split..],
        0.0,
        egui::TextFormat::simple(body_font, Color32::TRANSPARENT),
    );
    let galley = painter.layout_job(job);
    painter.galley(origin + Vec2::new(0.0, 38.0), galley, ink);
    if done {
        let tip = rect.right_bottom() - Vec2::new(22.0, 20.0);
        painter.add(Shape::convex_polygon(
            vec![tip, tip + Vec2::new(10.0, 0.0), tip + Vec2::new(5.0, 7.0)],
            light,
            egui::Stroke::NONE,
        ));
    }
}

/// Decorados en GPU: se decodifican en un hilo y solo se guardan unos pocos.
pub struct Scenes {
    ready: LruCache<Backdrop, TextureHandle>,
    pending: HashSet<Backdrop>,
    tx: Sender<(Backdrop, Option<ColorImage>)>,
    rx: Receiver<(Backdrop, Option<ColorImage>)>,
}

impl std::fmt::Debug for Scenes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scenes").finish_non_exhaustive()
    }
}

impl Scenes {
    pub fn new() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        let keep = NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN);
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

    pub fn get(&mut self, ctx: &egui::Context, backdrop: Backdrop) -> Option<TextureId> {
        while let Ok((key, image)) = self.rx.try_recv() {
            // Si no se pudo decodificar, sigue en `pending`: no se reintenta en bucle.
            if let Some(image) = image {
                self.pending.remove(&key);
                self.ready.put(
                    key,
                    ctx.load_texture("decorado", image, egui::TextureOptions::LINEAR),
                );
            }
        }
        if !self.ready.contains(&backdrop) && self.pending.insert(backdrop) {
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            let _ = std::thread::Builder::new()
                .name("decorado".into())
                .spawn(move || {
                    let image = image::load_from_memory(backdrop.bytes()).ok().map(|image| {
                        let rgb = image.to_rgb8();
                        ColorImage::from_rgb(
                            [rgb.width() as usize, rgb.height() as usize],
                            rgb.as_raw(),
                        )
                    });
                    let _ = tx.send((backdrop, image));
                    ctx.request_repaint();
                });
        }
        self.ready.get(&backdrop).map(TextureHandle::id)
    }
}

/// Rectángulo de un decorado 2:1 que llena `area`. Se recorta por la
/// izquierda (donde va el texto), nunca por el lado del objeto.
pub fn fit(area: Rect) -> Rect {
    let height = area.height().max(area.width() / 2.0);
    Rect::from_min_size(
        Pos2::new(area.right() - height * 2.0, area.center().y - height / 2.0),
        Vec2::new(height * 2.0, height),
    )
}

const FULL_UV: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1.0, 1.0),
};

pub fn image(painter: &Painter, rect: Rect, texture: TextureId, tint: Color32) {
    painter.image(texture, rect, FULL_UV, tint);
}

/// Color que SUMA luz a lo que hay debajo (alfa 0 premultiplicado).
pub fn additive(color: Color32, strength: f32) -> Color32 {
    let k = |v: u8| (f32::from(v) * strength.clamp(0.0, 1.0)) as u8;
    Color32::from_rgba_premultiplied(k(color.r()), k(color.g()), k(color.b()), 0)
}

pub fn horizontal_fade(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    quad_colors(painter, rect, [left, right, right, left]);
}

/// Sombra bajo el texto: plena a la izquierda y se apaga hacia la escena.
pub fn text_shade(painter: &Painter, area: Rect) {
    let solid = Rect::from_min_size(area.min, Vec2::new(area.width() * 0.26, area.height()));
    let fade = Rect::from_min_size(
        solid.right_top(),
        Vec2::new(area.width() * 0.32, area.height()),
    );
    painter.rect_filled(solid, 0, Color32::from_black_alpha(222));
    horizontal_fade(
        painter,
        fade,
        Color32::from_black_alpha(222),
        Color32::TRANSPARENT,
    );
}

pub fn vertical_fade(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    quad_colors(painter, rect, [top, top, bottom, bottom]);
}

fn quad_colors(painter: &Painter, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for (pos, color) in corners.into_iter().zip(colors) {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Resplandor elíptico que suma luz.
pub fn glow(painter: &Painter, center: Pos2, radius: Vec2, color: Color32, strength: f32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, additive(color, strength));
    const RINGS: [(f32, f32); 3] = [(0.35, 0.62), (0.68, 0.2), (1.0, 0.0)];
    const SIDES: u32 = 40;
    for (radius_k, light) in RINGS {
        for i in 0..SIDES {
            let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
            let offset = Vec2::new(a.cos() * radius.x, a.sin() * radius.y) * radius_k;
            mesh.colored_vertex(center + offset, additive(color, strength * light));
        }
    }
    for i in 0..SIDES {
        let j = (i + 1) % SIDES;
        mesh.add_triangle(0, 1 + i, 1 + j);
        for ring in 0..RINGS.len() as u32 - 1 {
            let (a, b) = (1 + ring * SIDES, 1 + (ring + 1) * SIDES);
            mesh.add_triangle(a + i, b + i, b + j);
            mesh.add_triangle(a + i, b + j, a + j);
        }
    }
    painter.add(Shape::mesh(mesh));
}

// --- Proyección -------------------------------------------------------------

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let len = dot(a, a).sqrt().max(1e-6);
    [a[0] / len, a[1] / len, a[2] / len]
}

/// Cámara de un render: proyecta puntos del mundo sobre su imagen.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    eye: V3,
    target: V3,
    /// Alto visible: ángulo en grados (perspectiva) o unidades (paralela).
    lens: Lens,
}

#[derive(Debug, Clone, Copy)]
enum Lens {
    Perspective(f32),
    Parallel(f32),
}

pub const ROOM_CAMERA: Camera = Camera {
    eye: [11.35, -16.55, 12.806],
    target: [-1.65, -1.55, 1.956],
    lens: Lens::Parallel(10.9),
};
pub const STAGE_CAMERA: Camera = Camera {
    eye: [-0.2, -10.6, 2.0],
    target: [-0.15, 0.0, 1.42],
    lens: Lens::Perspective(31.0),
};

impl Camera {
    /// `image`: rectángulo que ocupa el render completo en la pantalla.
    pub fn project(&self, image: Rect, point: V3) -> Pos2 {
        let forward = unit(sub(self.target, self.eye));
        let right = unit(cross(forward, [0.0, 0.0, 1.0]));
        let up = cross(right, forward);
        let v = sub(point, self.eye);
        let visible = match self.lens {
            Lens::Perspective(degrees) => {
                2.0 * (degrees.to_radians() / 2.0).tan() * dot(v, forward).max(0.1)
            }
            Lens::Parallel(height) => height,
        };
        let scale = image.height() / visible;
        image.center() + Vec2::new(dot(v, right) * scale, -dot(v, up) * scale)
    }
}

/// Malla que lleva el cuadrado unidad a la pantalla con `map` (u a la
/// derecha, v hacia abajo). Se subdivide para que la perspectiva no doble la
/// imagen. `shade(v)` da el color de cada fila.
pub fn warped(
    texture: Option<TextureId>,
    uv: Rect,
    map: impl Fn(f32, f32) -> Pos2,
    shade: impl Fn(f32) -> Color32,
) -> Shape {
    const N: u32 = 8;
    let mut mesh = Mesh::with_texture(texture.unwrap_or_default());
    for j in 0..=N {
        for i in 0..=N {
            let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
            // Sin textura, el punto blanco del atlas de fuentes.
            let uv = if texture.is_some() {
                uv.lerp_inside(Vec2::new(u, v))
            } else {
                egui::epaint::WHITE_UV
            };
            mesh.vertices.push(Vertex {
                pos: map(u, v),
                uv,
                color: shade(v),
            });
        }
    }
    for j in 0..N {
        for i in 0..N {
            let a = j * (N + 1) + i;
            mesh.add_triangle(a, a + 1, a + N + 1);
            mesh.add_triangle(a + 1, a + N + 2, a + N + 1);
        }
    }
    Shape::mesh(mesh)
}

/// Texto deformado: cada punto del bloque (en puntos lógicos) pasa por `map`.
pub fn warped_text(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    wrap: f32,
    map: impl Fn(Pos2) -> Pos2,
) -> Vec2 {
    let galley = painter.layout(text.to_owned(), font, color, wrap);
    let [w, h] = painter.ctx().fonts(|fonts| fonts.font_image_resolution());
    let to_unit = Vec2::new(1.0 / w.max(1) as f32, 1.0 / h.max(1) as f32);
    for row in &galley.rows {
        let mut mesh = row.row.visuals.mesh.clone();
        // El espacio donde se partió la línea no debe sangrar la siguiente.
        let indent = row
            .row
            .glyphs
            .iter()
            .find(|glyph| !glyph.chr.is_whitespace())
            .map_or(0.0, |glyph| glyph.pos.x);
        for vertex in &mut mesh.vertices {
            vertex.pos = map(vertex.pos + row.pos.to_vec2() - Vec2::new(indent, 0.0));
            vertex.uv = (vertex.uv.to_vec2() * to_unit).to_pos2();
        }
        painter.add(Shape::mesh(mesh));
    }
    galley.size()
}

/// Tamaño de letra con el que `text` cabe en `width` y como mucho `lines` líneas.
pub fn fitting_size(
    painter: &Painter,
    text: &str,
    family: impl Fn(f32) -> FontId,
    width: f32,
    lines: usize,
    max: f32,
    min: f32,
) -> f32 {
    let mut size = max;
    while size > min {
        let galley = painter.layout(text.to_owned(), family(size), Color32::WHITE, width);
        // Una palabra partida cuenta como que no cabe.
        let widest = text
            .split_whitespace()
            .map(|word| {
                painter
                    .layout_no_wrap(word.to_owned(), family(size), Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0, f32::max);
        if galley.rows.len() <= lines && widest <= width {
            break;
        }
        size -= 2.0;
    }
    size.max(min)
}

/// Lo que se ve en la cara de una caja: su portada o, si no hay, su nombre.
#[derive(Clone, Copy)]
pub enum Face<'a> {
    Cover(TextureId),
    Title(&'a str, theme::Palette),
}

/// Pinta una caja: cara y lomo derecho. `size` es el tamaño de la cara en
/// unidades cualesquiera (solo importa para componer el título).
pub fn game_box(
    painter: &Painter,
    face: Face<'_>,
    front: impl Fn(f32, f32) -> Pos2,
    spine: impl Fn(f32, f32) -> Pos2,
    size: Vec2,
    light: Color32,
    brightness: f32,
) {
    let gray = |k: f32| Color32::from_gray((255.0 * (k * brightness).clamp(0.0, 1.0)) as u8);
    let edge = theme::lerp_color(
        Color32::from_rgb(0x10, 0x0F, 0x16),
        light,
        0.42 * brightness,
    );
    painter.add(warped(None, FULL_UV, spine, |v| {
        theme::lerp_color(edge, Color32::BLACK, 0.55 * v)
    }));
    match face {
        Face::Cover(texture) => {
            painter.add(warped(Some(texture), FULL_UV, front, |v| {
                gray(1.0 - 0.10 * v)
            }));
        }
        Face::Title(title, palette) => {
            let dim = |c: Color32| theme::lerp_color(Color32::BLACK, c, brightness);
            painter.add(warped(None, FULL_UV, &front, |v| {
                dim(theme::lerp_color(
                    palette.top,
                    theme::lerp_color(palette.bottom, Color32::BLACK, 0.45),
                    v,
                ))
            }));
            // El título se compone en un lienzo fijo y se proyecta sobre la cara.
            let canvas = Vec2::new(300.0, 300.0 * size.y / size.x.max(0.01));
            let margin = 24.0;
            let width = canvas.x - margin * 2.0;
            let letter = fitting_size(painter, title, theme::poster, width, 4, 74.0, 20.0);
            warped_text(
                painter,
                title,
                theme::poster(letter),
                dim(palette.ink),
                width,
                |p| front((p.x + margin) / canvas.x, (p.y + margin) / canvas.y),
            );
        }
    }
}

/// La caja grande de la escena, de pie sobre la plataforma, con su reflejo.
/// `turn` en grados; `lift` la levanta (animación de entrada).
pub fn stage_box(
    painter: &Painter,
    image: Rect,
    face: Face<'_>,
    aspect: f32,
    light: Color32,
    lift: f32,
    alpha: f32,
) {
    const CENTER_X: f32 = 2.05;
    const FLOOR: f32 = 0.11;
    const DEPTH: f32 = 0.34;
    let aspect = aspect.clamp(0.55, 1.5);
    let mut height = if aspect > 0.95 { 2.75f32 } else { 3.25 };
    height = height.min(3.1 / aspect);
    let width = height * aspect;
    let (sin, cos) = (-27.0f32).to_radians().sin_cos();
    let place = |x: f32, y: f32, z: f32| {
        STAGE_CAMERA.project(image, [CENTER_X + x * cos - y * sin, x * sin + y * cos, z])
    };
    let top = FLOOR + lift + height;
    let front = |u: f32, v: f32| place((u - 0.5) * width, -DEPTH / 2.0, top - v * height);
    let spine = |u: f32, v: f32| place(width / 2.0, (u - 0.5) * DEPTH, top - v * height);

    // Reflejo: la misma cara, boca abajo y apagándose.
    let mirrored = |u: f32, v: f32| {
        place(
            (u - 0.5) * width,
            -DEPTH / 2.0,
            FLOOR - lift - v * height * 0.5,
        )
    };
    let fade = |v: f32| Color32::from_white_alpha((70.0 * alpha * (1.0 - v).powi(2)) as u8);
    if let Face::Cover(texture) = face {
        let uv = Rect::from_min_max(Pos2::new(0.0, 1.0), Pos2::new(1.0, 0.5));
        painter.add(warped(Some(texture), uv, mirrored, fade));
    }
    let shadow = place(0.0, -0.1, FLOOR);
    painter.add(
        egui::epaint::Shadow {
            offset: [0, 0],
            blur: 40,
            spread: 0,
            color: Color32::from_black_alpha((200.0 * alpha) as u8),
        }
        .as_shape(
            Rect::from_center_size(shadow, Vec2::new(image.height() * width / 6.6, 10.0)),
            5,
        ),
    );
    let mut painter = painter.clone();
    painter.set_opacity(alpha);
    game_box(
        &painter,
        face,
        front,
        spine,
        Vec2::new(width, height),
        light,
        1.0,
    );
}

/// Caja pequeña de la fila: gira hacia ti cuando está elegida (`t` = 1).
pub fn row_box(painter: &Painter, rect: Rect, face: Face<'_>, light: Color32, t: f32) {
    let angle = (30.0 - 36.0 * t).to_radians();
    let (sin, cos) = angle.sin_cos();
    let camera = rect.height() * 6.0;
    let depth = rect.height() * 0.12;
    let place = |x: f32, z: f32, v: f32| {
        let (px, pz) = (x * cos - z * sin, x * sin + z * cos);
        let k = camera / (camera + pz);
        rect.center() + Vec2::new(px * k, (v - 0.5) * rect.height() * k)
    };
    let half = rect.width() / 2.0;
    let front = |u: f32, v: f32| place((u - 0.5) * rect.width(), -depth / 2.0, v);
    // El lomo que queda a la vista depende de hacia dónde mira.
    let side = if angle > 0.0 { -half } else { half };
    let spine = |u: f32, v: f32| place(side, (u - 0.5) * depth, v);
    theme::soft_shadow(painter, rect.shrink(6.0), 4, 0.9);
    game_box(
        painter,
        face,
        front,
        spine,
        rect.size(),
        light,
        0.66 + 0.34 * t,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La proyección coincide con los renders (posiciones medidas en ellos).
    #[test]
    fn projection_matches_the_rendered_scenes() {
        let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(2000.0, 1000.0));
        let tv = ROOM_CAMERA.project(image, [0.0, 3.33, 1.74]);
        assert!((tv - Pos2::new(1408.0, 403.0)).length() < 3.0, "{tv:?}");
        let center = STAGE_CAMERA.project(image, [-0.15, 0.0, 1.42]);
        assert!((center - image.center()).length() < 0.1);
        assert!(STAGE_CAMERA.project(image, [2.05, 0.0, 0.0]).x > 1300.0);
    }

    #[test]
    fn scenes_fill_any_window_and_keep_the_right_side() {
        for size in [
            Vec2::new(960.0, 552.0),
            Vec2::new(1280.0, 712.0),
            Vec2::new(3440.0, 1300.0),
        ] {
            let area = Rect::from_min_size(Pos2::new(0.0, 48.0), size);
            let image = fit(area);
            assert!(image.expand(0.01).contains_rect(area));
            assert!((image.right() - area.right()).abs() < 0.01);
        }
    }

    #[test]
    fn room_map_has_the_eight_objects() {
        let map = RoomMap::load();
        for object in 1..=8 {
            let (image, place) = map.highlight(object).expect("objeto sin silueta");
            assert!(
                image.resolution()[0] > 20 && place.width() < 0.4,
                "{object}: {place:?}"
            );
        }
        assert!(map.highlight(9).is_none());
        assert_eq!(map.object_at(Vec2::new(1.408 / 2.0, 0.403)), Some(1));
        assert_eq!(map.object_at(Vec2::new(0.02, 0.5)), None);
    }

    #[test]
    fn every_scene_decodes() {
        let all = System::ALL.map(Backdrop::Console).into_iter();
        for scene in all.chain([Backdrop::Room, Backdrop::LightA, Backdrop::LightB]) {
            let image = image::load_from_memory(scene.bytes()).unwrap();
            assert_eq!(image.width(), image.height() * 2, "{scene:?}");
        }
    }
}
