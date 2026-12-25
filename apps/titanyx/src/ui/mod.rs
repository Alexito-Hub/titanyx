//! Interfaz: el cuarto (inicio), el garaje (consolas), el cine (juegos) y las
//! pantallas de gestión, con barra de título propia y pie con los botones.

pub mod consoles;
pub mod controls;
pub mod home;
pub mod library;
pub mod playing;
pub mod plugins;
pub mod scene;
pub mod settings;
pub mod system;
pub mod theme;
pub mod titlebar;

use eframe::egui::{Align2, Painter, Pos2, Rect};

use theme::font;

/// Pie sin fondo, sobre las pantallas con escena.
pub fn footer_over(painter: &Painter, area: Rect, status: &str, hints: &[(&str, &str)]) {
    let rect = Rect::from_min_max(Pos2::new(area.left() + 8.0, area.bottom() - 46.0), area.max);
    footer_content(painter, rect, status, hints);
}

fn footer_content(painter: &Painter, rect: Rect, status: &str, hints: &[(&str, &str)]) {
    let status = theme::elide(painter, status, &font(14.0), rect.width() * 0.55);
    painter.text(
        Pos2::new(rect.left() + 48.0, rect.center().y),
        Align2::LEFT_CENTER,
        status,
        font(14.0),
        theme::muted(),
    );

    let mut x = rect.right() - 48.0;
    for (letter, label) in hints.iter().rev() {
        let text_rect = painter.text(
            Pos2::new(x, rect.center().y),
            Align2::RIGHT_CENTER,
            *label,
            font(15.0),
            theme::text(),
        );
        let half = theme::button_glyph_width(letter) / 2.0;
        let glyph = Pos2::new(text_rect.left() - 7.0 - half, rect.center().y);
        theme::button_glyph(painter, glyph, letter, theme::text());
        x = glyph.x - half - 19.0;
    }
}
