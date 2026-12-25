//! Garaje: cada consola espera sobre su plataforma, con su propia luz.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Vec2};
use titanyx_launcher::System;

use super::home::system_title;
use super::scene::{self, Backdrop};
use super::theme::{self, display, font, poster};
use crate::App;
use crate::nav::Nav;

const INK: Color32 = Color32::from_rgb(0xF6, 0xF3, 0xEF);
const FADE: f32 = 0.35;

impl App {
    pub fn consoles_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        let systems = System::ALL;
        let last = systems.len() - 1;
        let mut open = false;
        for nav in navs {
            match nav {
                Nav::Left | Nav::PrevTab => {
                    self.home.selected = self.home.selected.saturating_sub(1)
                }
                Nav::Right | Nav::NextTab => {
                    self.home.selected = (self.home.selected + 1).min(last)
                }
                Nav::Confirm => open = true,
                Nav::Back => return self.go_home(),
                _ => {}
            }
        }
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let painter = ui.painter().with_clip_rect(self.window);
        painter.rect_filled(self.window, 0, Color32::from_rgb(0x07, 0x06, 0x0C));

        // Funde de una consola a otra cuando la nueva ya está decodificada.
        let image = scene::fit(self.window);
        for (index, &system) in systems.iter().enumerate() {
            let selected = index == self.home.selected;
            let ready = selected && self.scenes.get(&ctx, Backdrop::Console(system)).is_some();
            let id = egui::Id::unique(("garaje", index));
            let alpha = ctx.animate_bool_with_time(id, ready, FADE);
            if alpha > 0.0
                && let Some(texture) = self.scenes.get(&ctx, Backdrop::Console(system))
            {
                scene::image(
                    &painter,
                    image,
                    texture,
                    Color32::from_white_alpha((255.0 * alpha) as u8),
                );
            }
        }
        let dark = |alpha: u8| Color32::from_black_alpha(alpha);
        scene::text_shade(&painter, self.window);
        let top = Rect::from_min_size(self.window.min, Vec2::new(self.window.width(), 90.0));
        scene::vertical_fade(&painter, top, dark(190), dark(0));
        let floor = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - 210.0), area.max);
        scene::vertical_fade(&painter, floor, dark(0), dark(235));

        // Tocar la máquina también entra.
        let system = systems[self.home.selected];
        let light = scene::system_light(system);
        let machine = Rect::from_center_size(
            image.min + Vec2::new(1.29, 0.50) * image.height(),
            Vec2::new(0.72, 0.56) * image.height(),
        );
        open |= ui
            .interact(machine, egui::Id::unique("garaje-maquina"), Sense::click())
            .clicked();

        let left = area.left() + 56.0;
        if back_button(ui, Pos2::new(left + 22.0, area.top() + 30.0), false) {
            return self.go_home();
        }
        painter.text(
            Pos2::new(left + 60.0, area.top() + 30.0),
            Align2::LEFT_CENTER,
            "Consolas",
            display(20.0),
            INK,
        );

        let width = (area.width() * 0.42).min(600.0);
        let name = system_title(system).to_uppercase();
        // «PlayStation 4» va en una línea: el número suelto debajo queda mal.
        let lines = if name.len() > 14 { 2 } else { 1 };
        let size = scene::fitting_size(&painter, &name, poster, width, lines, 116.0, 48.0);
        let origin = Pos2::new(left, area.top() + area.height() * 0.14);
        // Letra inclinada, como en la carrocería de un coche.
        let block = scene::warped_text(&painter, &name, poster(size), INK, width, |p| {
            origin + Vec2::new(p.x + (size - p.y % (size * 1.2)) * 0.16, p.y * 0.86)
        });
        let mut y = origin.y + block.y * 0.86 + 20.0;
        let games = match self.count(system) {
            0 => "Aún no tienes juegos aquí".to_owned(),
            1 => "1 juego".to_owned(),
            n => format!("{n} juegos"),
        };
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            games,
            display(24.0),
            INK,
        );
        y += 36.0;
        let (status, color) = self.system_status_line(system);
        let status = painter.layout(status, font(15.0), color, width);
        painter.galley(Pos2::new(left, y), status.clone(), color);
        y += status.size().y + 24.0;
        let label = if self.is_installed(system) {
            "Entrar"
        } else {
            "Instalar y entrar"
        };
        let button = Rect::from_min_size(Pos2::new(left, y), Vec2::new(230.0, 60.0));
        open |= theme::light_button(
            ui,
            button,
            label,
            egui::Id::unique("garaje-entrar"),
            light,
            true,
            true,
        )
        .clicked();

        // Todas las consolas, abajo, con una línea encendida sobre la elegida.
        let gap = 10.0;
        let step = (area.width() - 112.0 + gap) / systems.len() as f32;
        for (index, &item) in systems.iter().enumerate() {
            let rect = Rect::from_min_size(
                Pos2::new(left + index as f32 * step, area.bottom() - 112.0),
                Vec2::new(step - gap, 50.0),
            );
            let response = ui.interact(
                rect,
                egui::Id::unique(("garaje-tab", index)),
                Sense::click(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, system_title(item))
            });
            if response.clicked() {
                self.home.selected = index;
            }
            let on = index == self.home.selected;
            let line = Rect::from_min_size(
                rect.min,
                Vec2::new(rect.width(), if on { 4.0 } else { 2.0 }),
            );
            if on {
                let halo = egui::epaint::Shadow {
                    offset: [0, 0],
                    blur: 16,
                    spread: 1,
                    color: light.gamma_multiply(0.8),
                };
                painter.add(halo.as_shape(line, 2));
            }
            painter.rect_filled(
                line,
                1,
                if on {
                    light
                } else {
                    Color32::from_white_alpha(70)
                },
            );
            let color = if on || response.hovered() {
                INK
            } else {
                INK.gamma_multiply(0.74)
            };
            painter.text(
                rect.min + Vec2::new(0.0, 28.0),
                Align2::LEFT_CENTER,
                item.label(),
                poster(21.0),
                color,
            );
        }
        if open {
            self.open_system(system);
        }
    }
}

/// Flecha redonda de volver, común a las pantallas con escena.
pub fn back_button(ui: &mut egui::Ui, center: Pos2, focused: bool) -> bool {
    let rect = Rect::from_center_size(center, Vec2::splat(40.0));
    let response = ui.interact(rect, egui::Id::unique("back"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Volver"));
    let lit = response.hovered() || focused;
    let t = ui.ctx().animate_bool_with_time(response.id, lit, 0.10);
    let painter = ui.painter();
    let fill = theme::lerp_color(Color32::from_black_alpha(130), INK, t);
    painter.rect_filled(rect, theme::CORNER, fill);
    painter.rect_stroke(
        rect,
        theme::CORNER,
        egui::Stroke::new(1.0, INK.gamma_multiply(0.4 + 0.6 * t)),
        egui::StrokeKind::Inside,
    );
    let ink = theme::lerp_color(INK, Color32::from_rgb(0x12, 0x0A, 0x1E), t);
    let stroke = egui::Stroke::new(2.4, ink);
    let tip = center + Vec2::new(-4.0, 0.0);
    painter.line_segment([center + Vec2::new(4.0, -8.0), tip], stroke);
    painter.line_segment([tip, center + Vec2::new(4.0, 8.0)], stroke);
    response.clicked()
}
