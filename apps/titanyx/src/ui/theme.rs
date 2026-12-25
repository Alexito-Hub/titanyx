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
            // Los colores del cuarto: noche morada, crema y luz de lámpara.
            Color32::from_rgb(0x0A, 0x07, 0x14),
            Color32::from_rgb(0x17, 0x10, 0x2B),
            Color32::from_rgb(0xFB, 0xF3, 0xE6),
            Color32::from_rgb(0xAE, 0xA2, 0xC2),
            Color32::from_rgb(0xFF, 0xC4, 0x6B),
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
            surface,
            surface_hi: lerp_color(surface, text, 0.08),
            line: lerp_color(surface, text, 0.12),
            text,
            muted,
            accent,
            accent_deep: lerp_color(accent, Color32::from_rgb(0xE8, 0x6A, 0x2C), 0.35),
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
/// Esquinas de toda la interfaz: rectas, como un cuadro de diálogo de juego.
pub const CORNER: u8 = 1;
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
    visuals.window_corner_radius = CornerRadius::same(CORNER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, c.text);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, c.text);
    visuals.widgets.inactive.bg_fill = c.surface_hi;
    visuals.widgets.inactive.weak_bg_fill = c.surface_hi;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(CORNER);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(CORNER);
    visuals.widgets.active.corner_radius = CornerRadius::same(CORNER);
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
    let radius = radius.min(f32::from(CORNER));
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
    if strength > 0.01 {
        let glow = epaint::Shadow {
            offset: [0, 0],
            blur: 24,
            spread: 2,
            color: accent().gamma_multiply(0.4 * strength * pulse(time)),
        };
        painter.add(glow.as_shape(rect, CORNER));
    }
    let _ = radius;
}

/// Anillo de selección: doble trazo que "respira". Se pinta DESPUÉS de la tarjeta.
pub fn selection_ring(painter: &Painter, rect: Rect, radius: f32, strength: f32, time: f64) {
    if strength > 0.01 {
        let color = accent().gamma_multiply(strength * (0.75 + 0.25 * pulse(time)));
        painter.rect_stroke(
            rect.expand(4.0),
            CORNER,
            Stroke::new(2.0, color),
            StrokeKind::Middle,
        );
    }
    let _ = radius;
}

/// Ancho del indicador de un botón (los nombres largos van en píldora).
pub fn button_glyph_width(letter: &str) -> f32 {
    match letter {
        "D-Pad" => 22.0,
        _ if letter.len() > 2 => 14.0 + letter.len() as f32 * 7.0,
        _ => 22.0,
    }
}

/// Indicador de botón de mando: la letra (A, B…) o la cruceta dibujada.
pub fn button_glyph(painter: &Painter, center: Pos2, letter: &str, fill: Color32) {
    let rect = Rect::from_center_size(center, Vec2::new(button_glyph_width(letter), 22.0));
    painter.rect_filled(rect, 11, fill);
    if letter == "D-Pad" {
        for size in [Vec2::new(12.0, 4.0), Vec2::new(4.0, 12.0)] {
            painter.rect_filled(Rect::from_center_size(center, size), 1, bg());
        }
        return;
    }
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
const POSTER: &str = "poster";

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
    // La misma Bahnschrift, estrecha y gruesa (es una fuente variable).
    let mut poster = display.clone();
    if let Some(bytes) = load("bahnschrift.ttf") {
        let tweak = egui::FontTweak {
            coords: egui::epaint::text::VariationCoords::new([(b"wght", 700.0), (b"wdth", 75.0)]),
            ..Default::default()
        };
        let data = egui::FontData::from_owned(bytes).tweak(tweak);
        fonts
            .font_data
            .insert(POSTER.into(), std::sync::Arc::new(data));
        poster.insert(0, POSTER.into());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name(POSTER.into()), poster);
    fonts
        .families
        .insert(egui::FontFamily::Name(DISPLAY.into()), display);
    ctx.set_fonts(fonts);
}

/// Fuente de títulos (Bahnschrift si está disponible).
pub fn display(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(DISPLAY.into()))
}

/// Letra de cartel: estrecha y gruesa, para nombres grandes.
pub fn poster(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(POSTER.into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Relleno con el color principal.
    Primary,
    Plain,
    Danger,
    Disabled,
}

/// Botón de toda la interfaz: recto y oscuro; al señalarlo (ratón, teclado o
/// mando) se enciende entero. `active` = opción puesta.
pub fn flat_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    look: Look,
    active: bool,
    focused: bool,
    id: egui::Id,
) -> egui::Response {
    let enabled = look != Look::Disabled;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let lit = enabled && (focused || response.hovered());
    let t = ui.ctx().animate_bool_with_time(id, lit, 0.10);
    let painter = ui.painter();
    let ink = Color32::from_rgb(0x12, 0x0A, 0x1E);
    let (fill, hot, label_color) = match look {
        Look::Primary => (accent(), text(), ink),
        Look::Danger => (DANGER.gamma_multiply(0.30), DANGER, text()),
        Look::Plain => (surface().gamma_multiply(0.86), text(), text()),
        Look::Disabled => (Color32::TRANSPARENT, Color32::TRANSPARENT, muted()),
    };
    painter.rect_filled(rect, CORNER, lerp_color(fill, hot, t));
    let edge = match look {
        Look::Danger => DANGER,
        _ if active => accent(),
        _ => lerp_color(line(), text(), t),
    };
    painter.rect_stroke(rect, CORNER, Stroke::new(1.0, edge), StrokeKind::Inside);
    if active {
        let mark = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 3.0), rect.max);
        painter.rect_filled(mark, 0, accent());
    }
    let color = if look == Look::Danger {
        label_color
    } else {
        lerp_color(label_color, ink, if enabled { t } else { 0.0 })
    };
    let size = (rect.height() * 0.40).clamp(13.0, 17.0);
    let label = elide(painter, label, &display(size), rect.width() - 10.0);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        display(size),
        color,
    );
    response
}

/// Botón principal inclinado, del color de la luz de la escena.
pub fn light_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    id: egui::Id,
    light: Color32,
    focused: bool,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let hot = ui
        .ctx()
        .animate_bool_with_time(id, enabled && (focused || response.hovered()), 0.15);
    let painter = ui.painter();
    let fill = if enabled {
        lerp_color(light, Color32::WHITE, 0.10 * hot)
    } else {
        surface_hi()
    };
    let slanted = |r: Rect| {
        let skew = r.height() * 0.22;
        vec![
            r.left_top() + Vec2::new(skew, 0.0),
            r.right_top(),
            r.right_bottom() - Vec2::new(skew, 0.0),
            r.left_bottom(),
        ]
    };
    if hot > 0.01 {
        let halo = epaint::Shadow {
            offset: [0, 4],
            blur: 30,
            spread: 0,
            color: light.gamma_multiply(0.45 * hot),
        };
        painter.add(halo.as_shape(rect.shrink2(Vec2::new(8.0, 2.0)), 8));
        painter.add(Shape::closed_line(
            slanted(rect.expand(5.0)),
            Stroke::new(2.0, Color32::WHITE.gamma_multiply(hot)),
        ));
    }
    painter.add(Shape::convex_polygon(slanted(rect), fill, Stroke::NONE));
    let ink = if enabled {
        Color32::from_rgb(0x0B, 0x07, 0x10)
    } else {
        muted()
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        poster(rect.height() * 0.42),
        ink,
    );
    response
}

/// Fondo «aurora»: degradado del tema + tres bandas de luz que ondulan
/// lentamente, teñidas con `tint`. Barato: tres mallas de ~150 vértices.
pub fn aurora(painter: &Painter, rect: Rect, tint: Color32, time: f64, strength: f32) {
    let _ = time;
    painter.rect_filled(rect, 0, bg());
    let glow = lerp_color(bg(), tint, 0.26 * strength);
    gradient_rect(painter, rect, 0.0, glow, bg());
}
