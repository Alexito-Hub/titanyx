//! Barra de título propia (la ventana no tiene marco del sistema).
//!
//! - Arrastrar mueve la ventana; doble clic maximiza/restaura.
//! - Controles en una cápsula: minimizar, maximizar y cerrar, con iconos
//!   vectoriales. Al pasar por encima, el botón se rellena; el de cerrar se
//!   vuelve rojo y su aspa gira 90°.
//! - Reloj centrado.

use std::f32::consts::FRAC_PI_2;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2, ViewportCommand};

use super::theme::{self, font};

pub const HEIGHT: f32 = 48.0;

pub fn show(ui: &mut egui::Ui) {
    egui::Panel::top("titlebar")
        .exact_size(HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::NONE.fill(theme::bg_top()))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let ctx = ui.ctx().clone();
            let painter = ui.painter().clone();

            // Fondo arrastrable (se registra primero: los botones quedan por encima).
            let drag = ui.interact(rect, egui::Id::unique("titlebar-drag"), Sense::click_and_drag());
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            if drag.double_clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }

            // Línea inferior con un toque de acento.
            painter.line_segment(
                [Pos2::new(rect.left(), rect.bottom() - 0.5), Pos2::new(rect.right(), rect.bottom() - 0.5)],
                Stroke::new(1.0, theme::line()),
            );

            // Marca: anillo de dos colores + nombre.
            let mark = Pos2::new(rect.left() + 28.0, rect.center().y);
            painter.circle_stroke(mark, 10.0, Stroke::new(3.0, theme::accent()));
            painter.circle_filled(mark + Vec2::new(4.0, -4.0), 4.0, theme::accent_deep());
            painter.text(mark + Vec2::new(20.0, 0.0), Align2::LEFT_CENTER, "Auralix", font(18.0), theme::text());

            // Reloj.
            let now = chrono::Local::now();
            painter.text(rect.center(), Align2::CENTER_CENTER, now.format("%H:%M").to_string(), font(17.0), theme::text());
            let to_next_minute = 60 - u64::from(chrono::Timelike::second(&now));
            ctx.request_repaint_after(std::time::Duration::from_secs(to_next_minute.max(1)));

            window_controls(ui, rect, maximized);
        });
}

fn window_controls(ui: &mut egui::Ui, bar: Rect, maximized: bool) {
    let ctx = ui.ctx().clone();
    let size = 30.0;
    let gap = 6.0;
    let capsule = Rect::from_min_size(
        Pos2::new(bar.right() - 14.0 - (size * 3.0 + gap * 2.0 + 12.0), bar.center().y - (size + 8.0) / 2.0),
        Vec2::new(size * 3.0 + gap * 2.0 + 12.0, size + 8.0),
    );
    let painter = ui.painter().clone();
    painter.rect_filled(capsule, (capsule.height() / 2.0) as u8, theme::surface());
    painter.rect_stroke(capsule, (capsule.height() / 2.0) as u8, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);

    let mut x = capsule.left() + 6.0 + size / 2.0;
    for kind in [Control::Minimize, Control::Maximize, Control::Close] {
        let center = Pos2::new(x, capsule.center().y);
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        let response = ui.interact(rect, egui::Id::unique(("window-control", kind as u8)), Sense::click());
        let hover = ctx.animate_bool_with_time(response.id, response.hovered(), 0.14);

        let fill = match kind {
            Control::Close => theme::lerp_color(theme::surface(), theme::DANGER, hover),
            _ => theme::lerp_color(theme::surface(), theme::surface_hi(), hover),
        };
        if kind == Control::Close && hover > 0.05 {
            theme::soft_shadow(&painter, rect, (size / 2.0) as u8, hover * 0.6);
        }
        painter.circle_filled(center, size / 2.0 * (0.86 + 0.14 * hover), fill);
        let ink = theme::lerp_color(theme::muted(), Color32::WHITE, hover);
        let stroke = Stroke::new(1.8, ink);
        match kind {
            Control::Minimize => {
                painter.line_segment([center + Vec2::new(-5.0, 0.0), center + Vec2::new(5.0, 0.0)], stroke);
            }
            Control::Maximize if maximized => {
                let back = Rect::from_center_size(center + Vec2::new(2.0, -2.0), Vec2::splat(8.0));
                let front = Rect::from_center_size(center + Vec2::new(-1.5, 1.5), Vec2::splat(8.0));
                painter.rect_stroke(back, 2, stroke, egui::StrokeKind::Middle);
                painter.rect_filled(front, 2, fill);
                painter.rect_stroke(front, 2, stroke, egui::StrokeKind::Middle);
            }
            Control::Maximize => {
                painter.rect_stroke(Rect::from_center_size(center, Vec2::splat(10.0)), 3, stroke, egui::StrokeKind::Middle);
            }
            Control::Close => {
                let rotation = egui::emath::Rot2::from_angle(hover * FRAC_PI_2);
                for d in [Vec2::new(5.0, 5.0), Vec2::new(5.0, -5.0)] {
                    let d = rotation * d;
                    painter.line_segment([center - d, center + d], stroke);
                }
            }
        }

        if response.clicked() {
            ctx.send_viewport_cmd(match kind {
                Control::Minimize => ViewportCommand::Minimized(true),
                Control::Maximize => ViewportCommand::Maximized(!maximized),
                Control::Close => ViewportCommand::Close,
            });
        }
        x += size + gap;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Minimize,
    Maximize,
    Close,
}
