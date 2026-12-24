//! Interfaz estilo consola: barra de título propia, inicio con las consolas
//! en tarjetas grandes, pantalla de cada sistema y pie con los botones.

pub mod controls;
pub mod home;
pub mod library;
pub mod playing;
pub mod plugins;
pub mod settings;
pub mod system;
pub mod theme;
pub mod titlebar;

use eframe::egui::{self, Align2, Pos2, Stroke};

use theme::font;

/// Pie: estado a la izquierda y ayudas de botones a la derecha.
pub fn footer(ui: &mut egui::Ui, status: &str, hints: &[(&str, &str)]) {
    egui::Panel::bottom("footer")
        .exact_size(52.0)
        .show_separator_line(false)
        .frame(egui::Frame::NONE.fill(theme::bg()))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter();
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 40.0, rect.top()),
                    Pos2::new(rect.right() - 40.0, rect.top()),
                ],
                Stroke::new(1.0, theme::line()),
            );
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
                let glyph = Pos2::new(text_rect.left() - 18.0, rect.center().y);
                theme::button_glyph(painter, glyph, letter, theme::text());
                x = glyph.x - 30.0;
            }
        });
}
