//! Identidad visual de Titanyx: interfaz de consola, oscura, con tarjetas
//! grandes, esquinas redondeadas y un anillo de selección animado.
//! Todo se dibuja con primitivas propias (sin imágenes ni marcas de terceros).

use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Vec2, epaint,
};
use titanyx_launcher::System;
use titanyx_plugins::ThemeSpec;

/// Paleta activa. Empieza con el tema oscuro de serie; un plugin de tema la
/// sustituye en caliente con [`set_theme`].
#[derive(Debug, Clone)]
struct Colors {
    bg: Color32,
    bg_top: Color32,
    surface: Color32,
    surface_hi: Color32,
    line: Color32,
    text: Color32,
    muted: Color32,
    accent: Color32,
    accent_deep: Color32,
    tiles: HashMap<String, (Color32, Color32)>,
}

impl Colors {
    fn builtin() -> Self {
        Self::derive(
            Color32::from_rgb(0x0E, 0x10, 0x16),
            Color32::from_rgb(0x1A, 0x1E, 0x29),
            Color32::from_rgb(0xEE, 0xF1, 0xF6),
            Color32::from_rgb(0x8C, 0x95, 0xA8),
            Color32::from_rgb(0x2F, 0xD3, 0xC5),
        )
    }

    /// Los tonos intermedios se derivan de los cinco básicos del tema.
    fn derive(
        bg: Color32,
        surface: Color32,
        text: Color32,
        muted: Color32,
        accent: Color32,
    ) -> Self {
        Self {
            bg,
            bg_top: lerp_color(bg, surface, 0.6),
            surface,
            surface_hi: lerp_color(surface, text, 0.08),
            line: lerp_color(surface, text, 0.12),
            text,
            muted,
            accent,
            accent_deep: lerp_color(accent, Color32::from_rgb(0x1B, 0x5F, 0xD6), 0.6),
            tiles: HashMap::new(),
        }
    }

    fn is_light(&self) -> bool {
        luminance(self.bg) > 0.5
    }
}

static COLORS: LazyLock<RwLock<Colors>> = LazyLock::new(|| RwLock::new(Colors::builtin()));

fn colors() -> std::sync::RwLockReadGuard<'static, Colors> {
    COLORS.read().unwrap_or_else(|e| e.into_inner())
}

pub fn bg() -> Color32 {
    colors().bg
}
pub fn bg_top() -> Color32 {
    colors().bg_top
}
pub fn surface() -> Color32 {
    colors().surface
}
pub fn surface_hi() -> Color32 {
    colors().surface_hi
}
pub fn line() -> Color32 {
    colors().line
}
pub fn text() -> Color32 {
    colors().text
}
pub fn muted() -> Color32 {
    colors().muted
}
pub fn accent() -> Color32 {
    colors().accent
}
pub fn accent_deep() -> Color32 {
    colors().accent_deep
}
pub const DANGER: Color32 = Color32::from_rgb(0xE5, 0x3A, 0x4F);
pub const WARN: Color32 = Color32::from_rgb(0xF2, 0xB1, 0x3C);

/// Aplica un tema de plugin (`None` = tema de serie) y reconfigura egui.
pub fn set_theme(ctx: &egui::Context, spec: Option<&ThemeSpec>) {
    let colors = match spec {
        None => Colors::builtin(),
        Some(spec) => {
            let mut colors = Colors::derive(
                hex(&spec.background).unwrap_or(Colors::builtin().bg),
                hex(&spec.surface).unwrap_or(Colors::builtin().surface),
                hex(&spec.text).unwrap_or(Colors::builtin().text),
                hex(&spec.muted).unwrap_or(Colors::builtin().muted),
                hex(&spec.accent).unwrap_or(Colors::builtin().accent),
            );
            colors.tiles = spec
                .tiles
                .iter()
                .filter_map(|(system, [top, bottom])| {
                    Some((system.clone(), (hex(top)?, hex(bottom)?)))
                })
                .collect();
            colors
        }
    };
    *COLORS.write().unwrap_or_else(|e| e.into_inner()) = colors;
    apply(ctx);
}

/// `#RRGGBB` → color (los plugins ya vienen validados).
fn hex(text: &str) -> Option<Color32> {
    let value = u32::from_str_radix(text.strip_prefix('#')?, 16).ok()?;
    Some(Color32::from_rgb(
        (value >> 16) as u8,
        (value >> 8) as u8,
        value as u8,
    ))
}

fn luminance(color: Color32) -> f32 {
    (0.2126 * f32::from(color.r()) + 0.7152 * f32::from(color.g()) + 0.0722 * f32::from(color.b()))
        / 255.0
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub top: Color32,
    pub bottom: Color32,
    /// Color del texto sobre la tarjeta.
    pub ink: Color32,
}

/// Colores de la tarjeta de cada sistema (propios, no colores de marca).
/// Un tema puede sustituirlos; el texto se elige según el brillo del fondo.
pub fn palette(system: System) -> Palette {
    let custom = colors().tiles.get(system.id()).copied();
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let (top, bottom) = custom.unwrap_or_else(|| {
        let (top, bottom) = match system {
            System::Arcade => ([0xFF, 0x7A, 0x45], [0xD6, 0x2F, 0x5E]),
            System::Nes => ([0xE0, 0x3E, 0x52], [0x86, 0x16, 0x2E]),
            System::Snes => ([0x8B, 0x7C, 0xF6], [0x45, 0x34, 0xB8]),
            System::GameBoyAdvance => ([0x58, 0x7C, 0xFF], [0x2A, 0x3C, 0xB8]),
            System::Ps1 => ([0xB4, 0xBC, 0xCA], [0x5E, 0x66, 0x78]),
            System::Ps2 => ([0x2A, 0x4F, 0xB8], [0x0C, 0x1A, 0x52]),
            System::GameCube => ([0x9A, 0x6B, 0xF0], [0x4A, 0x27, 0x96]),
            System::Wii => ([0xF2, 0xF6, 0xFB], [0xA9, 0xBC, 0xD2]),
            System::Ps3 => ([0x4A, 0x4F, 0x5C], [0x15, 0x17, 0x1D]),
            System::Ps4 => ([0x1C, 0x8E, 0xF2], [0x08, 0x3B, 0x7A]),
        };
        (rgb(top), rgb(bottom))
    });
    let ink = if luminance(lerp_color(top, bottom, 0.5)) > 0.55 {
        Color32::from_rgb(0x14, 0x18, 0x22)
    } else {
        Color32::from_rgb(0xF4, 0xF6, 0xFA)
    };
    Palette { top, bottom, ink }
}

pub fn apply(ctx: &egui::Context) {
    let c = colors().clone();
    let mut visuals = if c.is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.panel_fill = c.bg;
    visuals.window_fill = c.surface;
    visuals.extreme_bg_color = c.surface;
    visuals.selection.bg_fill = c.accent.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0, c.accent);
    visuals.hyperlink_color = c.accent;
    visuals.window_corner_radius = CornerRadius::same(18);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c.text);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, c.text);
    visuals.widgets.inactive.bg_fill = c.surface_hi;
    visuals.widgets.inactive.weak_bg_fill = c.surface_hi;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(12);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(12);
    visuals.widgets.active.corner_radius = CornerRadius::same(12);
    // El tema lo decide Titanyx (o el plugin), no el modo claro/oscuro de Windows.
    ctx.set_theme(if c.is_light() {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    });
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        use egui::TextStyle::*;
        style
            .text_styles
            .insert(Heading, FontId::proportional(30.0));
        style.text_styles.insert(Body, FontId::proportional(16.0));
        style.text_styles.insert(Button, FontId::proportional(16.0));
        style.text_styles.insert(Small, FontId::proportional(13.0));
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    });
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Rectángulo redondeado con degradado vertical (malla en abanico + borde
/// suavizado), para las tarjetas.
pub fn gradient_rect(painter: &Painter, rect: Rect, radius: f32, top: Color32, bottom: Color32) {
    let radius = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let color_at = |y: f32| {
        lerp_color(
            top,
            bottom,
            ((y - rect.top()) / rect.height()).clamp(0.0, 1.0),
        )
    };
    let corners = [
        (
            Pos2::new(rect.right() - radius, rect.top() + radius),
            -90.0f32,
        ),
        (
            Pos2::new(rect.right() - radius, rect.bottom() - radius),
            0.0,
        ),
        (
            Pos2::new(rect.left() + radius, rect.bottom() - radius),
            90.0,
        ),
        (Pos2::new(rect.left() + radius, rect.top() + radius), 180.0),
    ];
    let mut mesh = Mesh::default();
    let center = rect.center();
    mesh.colored_vertex(center, color_at(center.y));
    const STEPS: usize = 10;
    for (c, start) in corners {
        for i in 0..=STEPS {
            let angle = (start + 90.0 * i as f32 / STEPS as f32).to_radians();
            let point = c + Vec2::new(angle.cos(), angle.sin()) * radius;
            mesh.colored_vertex(point, color_at(point.y));
        }
    }
    let ring = (mesh.vertices.len() - 1) as u32;
    for i in 0..ring {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % ring);
    }
    painter.add(Shape::mesh(mesh));
    // El borde de la malla no tiene antialiasing: un trazo fino lo suaviza.
    painter.rect_stroke(
        rect,
        radius as u8,
        Stroke::new(1.0, lerp_color(top, bottom, 0.5)),
        StrokeKind::Inside,
    );
}

pub fn soft_shadow(painter: &Painter, rect: Rect, radius: u8, strength: f32) {
    let shadow = epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha((140.0 * strength) as u8),
    };
    painter.add(shadow.as_shape(rect, radius));
}

fn pulse(time: f64) -> f32 {
    (((time * 2.4).sin() as f32) * 0.5 + 0.5) * 0.6 + 0.4
}

/// Halo de la selección: se pinta ANTES que la tarjeta, para quedar detrás.
pub fn selection_glow(painter: &Painter, rect: Rect, radius: f32, strength: f32, time: f64) {
    if strength <= 0.01 {
        return;
    }
    let glow = epaint::Shadow {
        offset: [0, 0],
        blur: 26,
        spread: 4,
        color: accent().gamma_multiply(0.5 * strength * pulse(time)),
    };
    painter.add(glow.as_shape(rect.expand(7.0), (radius + 7.0) as u8));
}

/// Anillo de selección: doble trazo que "respira". Se pinta DESPUÉS de la tarjeta.
pub fn selection_ring(painter: &Painter, rect: Rect, radius: f32, strength: f32, time: f64) {
    if strength <= 0.01 {
        return;
    }
    let pulse = pulse(time);
    let outer = rect.expand(7.0);
    painter.rect_stroke(
        outer,
        (radius + 7.0) as u8,
        Stroke::new(3.5, text().gamma_multiply(strength)),
        StrokeKind::Middle,
    );
    painter.rect_stroke(
        outer.expand(3.0),
        (radius + 10.0) as u8,
        Stroke::new(1.5, accent().gamma_multiply(strength * pulse)),
        StrokeKind::Middle,
    );
}

/// Indicador de botón de mando: círculo con la letra (A, B…).
pub fn button_glyph(painter: &Painter, center: Pos2, letter: &str, fill: Color32) {
    painter.circle_filled(center, 11.0, fill);
    painter.text(center, Align2::CENTER_CENTER, letter, font(13.0), bg());
}

/// Recorta con "…" para que quepa en `max_width`.
pub fn elide(painter: &Painter, text: &str, font_id: &FontId, max_width: f32) -> String {
    let width = |s: &str| {
        painter
            .layout_no_wrap(s.to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max_width {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "…";
        if width(&candidate) <= max_width {
            return candidate;
        }
    }
    "…".to_owned()
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

/// Barra de progreso redondeada; `None` = indeterminada (barrido animado).
pub fn progress_bar(painter: &Painter, rect: Rect, fraction: Option<f32>, time: f64) {
    let radius = (rect.height() / 2.0) as u8;
    painter.rect_filled(rect, radius, surface_hi());
    let fill = match fraction {
        Some(f) => Rect::from_min_size(
            rect.min,
            Vec2::new(rect.width() * f.clamp(0.0, 1.0), rect.height()),
        ),
        None => {
            let t = (time * 0.8).fract() as f32;
            let w = rect.width() * 0.3;
            let x = rect.left() - w + (rect.width() + w) * t;
            Rect::from_min_max(
                Pos2::new(x.max(rect.left()), rect.top()),
                Pos2::new((x + w).min(rect.right()), rect.bottom()),
            )
        }
    };
    if fill.width() > 1.0 {
        gradient_rect(painter, fill, f32::from(radius), accent(), accent_deep());
    }
}

/// Recorte de UV para llenar `target` manteniendo la proporción (como CSS `cover`).
pub fn cover_uv(image: Vec2, target: Vec2) -> Rect {
    let (ia, ta) = (image.x / image.y.max(1.0), target.x / target.y.max(1.0));
    if ia > ta {
        let w = ta / ia;
        Rect::from_min_max(
            Pos2::new((1.0 - w) / 2.0, 0.0),
            Pos2::new((1.0 + w) / 2.0, 1.0),
        )
    } else {
        let h = ia / ta;
        Rect::from_min_max(
            Pos2::new(0.0, (1.0 - h) / 2.0),
            Pos2::new(1.0, (1.0 + h) / 2.0),
        )
    }
}

// --- Identidad: tipografía, fondo aurora y formas propias ------------------

const DISPLAY: &str = "display";

/// Carga fuentes del sistema si existen (no se redistribuyen con Titanyx):
/// Segoe UI para el texto y Bahnschrift para títulos. Sin ellas, se usan las
/// de egui. La familia `display` existe siempre.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let fonts_dir = std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts"));
    let load = |file: &str| {
        fonts_dir
            .as_ref()
            .and_then(|dir| std::fs::read(dir.join(file)).ok())
    };

    if let Some(bytes) = load("segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        if let Some(list) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            list.insert(0, "segoe".into());
        }
    }
    let mut display = fonts
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bytes) = load("bahnschrift.ttf") {
        fonts.font_data.insert(
            "bahnschrift".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        display.insert(0, "bahnschrift".into());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name(DISPLAY.into()), display);
    ctx.set_fonts(fonts);
}

/// Fuente de títulos (Bahnschrift si está disponible).
pub fn display(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(DISPLAY.into()))
}

/// Fondo «aurora»: degradado del tema + tres bandas de luz que ondulan
/// lentamente, teñidas con `tint`. Barato: tres mallas de ~150 vértices.
pub fn aurora(painter: &Painter, rect: Rect, tint: Color32, time: f64, strength: f32) {
    let base = bg();
    painter.rect_filled(rect, 0, base);
    let glow = lerp_color(base, tint, 0.22 * strength);
    gradient_rect(painter, rect, 0.0, glow, base);

    let t = time as f32;
    let bands = [
        (0.30, 0.10, 0.9, 0.55, tint),
        (0.42, 0.13, 1.3, 0.35, lerp_color(tint, accent(), 0.5)),
        (
            0.22,
            0.08,
            0.6,
            0.30,
            lerp_color(tint, Color32::WHITE, 0.25),
        ),
    ];
    const COLUMNS: usize = 48;
    for (k, (center, amplitude, speed, alpha, color)) in bands.into_iter().enumerate() {
        let mut mesh = Mesh::default();
        let thickness = rect.height() * 0.20;
        for i in 0..=COLUMNS {
            let fx = i as f32 / COLUMNS as f32;
            let x = rect.left() + fx * rect.width();
            let wave = (fx * 5.0 + t * 0.25 * speed + k as f32 * 1.7).sin() * 0.6
                + (fx * 11.0 - t * 0.17 * speed + k as f32).sin() * 0.4;
            let y = rect.top() + rect.height() * (center + amplitude * wave);
            // Brillo que se desvanece hacia los bordes laterales.
            let edge = (fx * std::f32::consts::PI).sin().max(0.0).powf(0.8);
            let core = color.gamma_multiply(alpha * strength * edge * 0.55);
            mesh.colored_vertex(Pos2::new(x, y - thickness), Color32::TRANSPARENT);
            mesh.colored_vertex(Pos2::new(x, y), core);
            mesh.colored_vertex(Pos2::new(x, y + thickness * 0.6), Color32::TRANSPARENT);
        }
        for i in 0..COLUMNS as u32 {
            let (a, b) = (i * 3, (i + 1) * 3);
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
            mesh.add_triangle(a + 1, a + 2, b + 1);
            mesh.add_triangle(b + 1, a + 2, b + 2);
        }
        painter.add(Shape::mesh(mesh));
    }
    // Viñeta inferior para dar profundidad y legibilidad al pie.
    let bottom = Rect::from_min_max(
        Pos2::new(rect.left(), rect.bottom() - rect.height() * 0.35),
        rect.max,
    );
    gradient_rect(
        painter,
        bottom,
        0.0,
        Color32::TRANSPARENT,
        base.gamma_multiply(0.85),
    );
}

/// Contorno con esquinas cortadas (chaflán): el «marco de escenario».
pub fn chamfer_path(rect: Rect, cut: f32) -> Vec<Pos2> {
    vec![
        Pos2::new(rect.left() + cut, rect.top()),
        Pos2::new(rect.right() - cut, rect.top()),
        Pos2::new(rect.right(), rect.top() + cut),
        Pos2::new(rect.right(), rect.bottom() - cut),
        Pos2::new(rect.right() - cut, rect.bottom()),
        Pos2::new(rect.left() + cut, rect.bottom()),
        Pos2::new(rect.left(), rect.bottom() - cut),
        Pos2::new(rect.left(), rect.top() + cut),
    ]
}

pub fn chamfer_frame(painter: &Painter, rect: Rect, cut: f32, fill: Color32, stroke: Stroke) {
    painter.add(Shape::convex_polygon(
        chamfer_path(rect, cut),
        fill,
        Stroke::NONE,
    ));
    painter.add(Shape::closed_line(chamfer_path(rect, cut), stroke));
}

/// Botón inclinado (paralelogramo) con degradado y brillo al enfocarlo.
pub fn slanted_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    id: egui::Id,
    focused: bool,
    enabled: bool,
) -> egui::Response {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hot = ui
        .ctx()
        .animate_bool_with_time(id, enabled && (focused || response.hovered()), 0.15);
    let painter = ui.painter();
    let skew = rect.height() * 0.32;
    let points = vec![
        Pos2::new(rect.left() + skew, rect.top()),
        rect.right_top(),
        Pos2::new(rect.right() - skew, rect.bottom()),
        rect.left_bottom(),
    ];
    if hot > 0.01 {
        let glow = epaint::Shadow {
            offset: [0, 6],
            blur: 26,
            spread: 0,
            color: accent().gamma_multiply(0.45 * hot),
        };
        painter.add(glow.as_shape(rect.shrink2(Vec2::new(skew / 2.0, 0.0)), 8));
    }
    let (top, bottom) = if enabled {
        (
            lerp_color(accent(), Color32::WHITE, 0.15 * hot),
            accent_deep(),
        )
    } else {
        (surface_hi(), surface())
    };
    // Degradado horizontal aproximado con dos triángulos de color por vértice.
    let mut mesh = Mesh::default();
    mesh.colored_vertex(points[0], top);
    mesh.colored_vertex(points[1], lerp_color(top, bottom, 0.6));
    mesh.colored_vertex(points[2], bottom);
    mesh.colored_vertex(points[3], lerp_color(top, bottom, 0.4));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::closed_line(
        points,
        Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.18 + 0.3 * hot)),
    ));
    let ink = if enabled {
        Color32::from_rgb(0x08, 0x12, 0x16)
    } else {
        muted()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        display(21.0),
        ink,
    );
    response
}

/// Chip informativo con icono dibujado; devuelve su rectángulo.
pub fn chip(
    painter: &Painter,
    left_center: Pos2,
    label: &str,
    icon: impl Fn(&Painter, Pos2, Color32),
) -> Rect {
    let galley = painter.layout_no_wrap(label.to_owned(), font(13.0), text());
    let rect = Rect::from_min_size(
        Pos2::new(left_center.x, left_center.y - 15.0),
        Vec2::new(galley.size().x + 44.0, 30.0),
    );
    painter.rect_filled(rect, 15, Color32::from_black_alpha(90));
    painter.rect_stroke(
        rect,
        15,
        Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.10)),
        StrokeKind::Inside,
    );
    icon(
        painter,
        Pos2::new(rect.left() + 17.0, rect.center().y),
        accent(),
    );
    painter.galley(
        Pos2::new(rect.left() + 32.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text(),
    );
    rect
}

/// Logo «Monolito» (mismas coordenadas que `assets/brand/titanyx-mark.svg`,
/// lienzo de 128×128) centrado en `center` con `size` px de lado.
pub fn logo_mark(painter: &Painter, center: Pos2, size: f32) {
    const ACCENT: Color32 = Color32::from_rgb(0x2F, 0xD3, 0xC5);
    const INK: Color32 = Color32::from_rgb(0xEE, 0xF1, 0xF6);
    const SHIELD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x24);
    let scale = size / 128.0;
    let origin = center - Vec2::splat(size / 2.0);
    let points = |coords: &[(f32, f32)]| -> Vec<Pos2> {
        coords
            .iter()
            .map(|&(x, y)| origin + Vec2::new(x, y) * scale)
            .collect()
    };
    let shield = points(&[
        (20.0, 8.0),
        (108.0, 8.0),
        (120.0, 20.0),
        (120.0, 90.0),
        (64.0, 120.0),
        (8.0, 90.0),
        (8.0, 20.0),
    ]);
    painter.add(Shape::convex_polygon(shield.clone(), SHIELD, Stroke::NONE));
    painter.add(Shape::closed_line(
        shield,
        Stroke::new((3.5 * scale).max(1.2), ACCENT),
    ));
    painter.add(Shape::convex_polygon(
        points(&[(30.0, 28.0), (98.0, 28.0), (92.0, 40.0), (36.0, 40.0)]),
        INK,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        points(&[(55.0, 40.0), (73.0, 40.0), (73.0, 62.0), (55.0, 74.0)]),
        INK,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        points(&[
            (55.0, 80.0),
            (73.0, 68.0),
            (73.0, 94.0),
            (64.0, 102.0),
            (55.0, 94.0),
        ]),
        ACCENT,
        Stroke::NONE,
    ));
}
