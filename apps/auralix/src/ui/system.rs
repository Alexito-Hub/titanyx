//! Pantalla de un sistema, estilo consola: fila grande de carátulas con el
//! título del juego elegido encima y una barra de acción («Jugar» + datos del
//! fichero) debajo. Si falta el emulador o núcleo, se instala solo.

use auralix_launcher::System;
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};

use super::home::{engine_name, install_progress_text, system_facts, system_title};
use super::theme::{self, display, font};
use crate::App;
use crate::installs::InstallState;
use crate::nav::Nav;

/// Carátula de la fila (cuadrada, como en las consolas actuales).
const CARD: f32 = 232.0;
const GAP: f32 = 24.0;

impl App {
    pub fn system_screen(&mut self, ui: &mut egui::Ui, system: System, navs: &[Nav]) {
        for nav in navs {
            let last = self.games.len().saturating_sub(1);
            let selected = &mut self.system_view.selected;
            match nav {
                Nav::Back => return self.go_home(),
                Nav::Left => *selected = selected.saturating_sub(1),
                Nav::Right => *selected = (*selected + 1).min(last),
                Nav::Confirm => {
                    if let Some(InstallState::Failed(_)) = self.installs.state(system.package()) {
                        self.installs.request(system.package());
                    } else if let Some(game) = self.games.get(self.system_view.selected).cloned() {
                        self.launch(&game);
                    } else if self.folders.is_empty() {
                        self.show_library = true;
                    }
                }
                _ => {}
            }
        }

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        let palette = theme::palette(system);
        theme::aurora(ui.painter(), area, palette.top, time, 0.8);
        let painter = ui.painter().clone();

        // Cabecera: volver, fabricante y nombre del sistema; motor a la derecha.
        let back_center = Pos2::new(area.left() + 64.0, area.top() + 56.0);
        let back = ui.interact(Rect::from_center_size(back_center, Vec2::splat(44.0)), egui::Id::unique("back"), Sense::click());
        let hover = ui.ctx().animate_bool_with_time(back.id, back.hovered(), 0.12);
        painter.circle_filled(back_center, 22.0, theme::lerp_color(Color32::from_black_alpha(90), theme::surface_hi(), hover));
        painter.circle_stroke(back_center, 22.0, Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.12)));
        let chevron = Stroke::new(2.4, theme::text());
        painter.line_segment([back_center + Vec2::new(4.0, -8.0), back_center + Vec2::new(-4.0, 0.0)], chevron);
        painter.line_segment([back_center + Vec2::new(-4.0, 0.0), back_center + Vec2::new(4.0, 8.0)], chevron);
        if back.clicked() {
            return self.go_home();
        }
        let (maker, year, _) = system_facts(system);
        painter.text(back_center + Vec2::new(40.0, -14.0), Align2::LEFT_CENTER, format!("{maker}  ·  {year}"), display(13.0), theme::accent());
        painter.text(back_center + Vec2::new(39.0, 10.0), Align2::LEFT_CENTER, system_title(system), display(32.0), theme::text());
        let games = self.games.len();
        let counter = if games == 0 { engine_name(system) } else { format!("{} / {games}  ·  {}", self.system_view.selected + 1, engine_name(system)) };
        painter.text(Pos2::new(area.right() - 56.0, back_center.y), Align2::RIGHT_CENTER, counter, font(15.0), theme::muted());

        let mut y = area.top() + 110.0;
        if !self.is_installed(system) {
            y = self.install_card(ui, system, Rect::from_min_size(Pos2::new(area.left() + 56.0, y), Vec2::new(area.width() - 112.0, 92.0)), time);
            y += 14.0;
        }
        if let Some(note) = system.user_requirement() {
            y = note_card(&painter, Rect::from_min_size(Pos2::new(area.left() + 56.0, y), Vec2::new(area.width() - 112.0, 0.0)), note);
            y += 14.0;
        }

        let content = Rect::from_min_max(Pos2::new(area.left(), y), Pos2::new(area.right(), area.bottom() - 8.0));
        if self.games.is_empty() {
            self.empty_state(ui, content, system);
            return;
        }
        self.games_row(ui, content, system, time);
    }

    fn install_card(&mut self, ui: &mut egui::Ui, system: System, rect: Rect, time: f64) -> f32 {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 20, theme::surface());
        let package = system.package();
        let name = package.display_name();
        let (title, detail, fraction, failed) = match self.installs.state(package) {
            Some(InstallState::Running(progress)) => {
                let fraction = match progress {
                    auralix_installer::Progress::Downloading { done, total: Some(total) } if total > 0 => {
                        Some(done as f32 / total as f32)
                    }
                    _ => None,
                };
                (format!("Preparando {name}"), install_progress_text(&name, &progress), fraction, false)
            }
            Some(InstallState::Failed(error)) => (format!("No se pudo instalar {name}"), error, Some(0.0), true),
            Some(InstallState::Done(_)) => (format!("{name} instalado"), "Listo".to_owned(), Some(1.0), false),
            _ => (format!("Preparando {name}"), "En cola…".to_owned(), None, false),
        };
        let left = rect.left() + 24.0;
        painter.text(Pos2::new(left, rect.top() + 20.0), Align2::LEFT_TOP, title, font(19.0), theme::text());
        let detail = theme::elide(&painter, &detail, &font(14.0), rect.width() - 220.0);
        painter.text(
            Pos2::new(left, rect.top() + 48.0),
            Align2::LEFT_TOP,
            detail,
            font(14.0),
            if failed { theme::DANGER } else { theme::muted() },
        );
        if failed {
            let button = Rect::from_min_size(Pos2::new(rect.right() - 170.0, rect.center().y - 20.0), Vec2::new(146.0, 40.0));
            let response = ui.interact(button, egui::Id::unique("retry"), Sense::click());
            let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
            painter.rect_filled(button, 20, theme::lerp_color(theme::surface_hi(), theme::accent(), 0.3 + 0.4 * hover));
            painter.text(button.center(), Align2::CENTER_CENTER, "Reintentar", font(15.0), theme::text());
            if response.clicked() {
                self.installs.request(package);
            }
        } else {
            let bar = Rect::from_min_size(Pos2::new(left, rect.bottom() - 22.0), Vec2::new(rect.width() - 48.0, 8.0));
            theme::progress_bar(&painter, bar, fraction, time);
        }
        rect.bottom()
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, area: Rect, system: System) {
        let painter = ui.painter().clone();
        let center = Pos2::new(area.center().x, area.top() + area.height() * 0.32);
        let (title, body) = if self.folders.is_empty() {
            ("Tu biblioteca está vacía", "Añade la carpeta donde guardas tus juegos y Auralix detectará el sistema de cada uno.".to_owned())
        } else if self.scanning {
            ("Buscando juegos…", self.scan_status.clone())
        } else {
            ("Sin juegos de este sistema", format!("No hay juegos de {} en tus carpetas.", system_title(system)))
        };
        painter.text(center, Align2::CENTER_CENTER, title, font(24.0), theme::text());
        painter.text(center + Vec2::new(0.0, 36.0), Align2::CENTER_CENTER, body, font(15.0), theme::muted());
        let button = Rect::from_center_size(center + Vec2::new(0.0, 96.0), Vec2::new(220.0, 48.0));
        let response = ui.interact(button, egui::Id::unique("empty-add"), Sense::click());
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
        theme::gradient_rect(&painter, button, 24.0, theme::lerp_color(theme::accent(), egui::Color32::WHITE, 0.1 * hover), theme::accent_deep());
        painter.text(button.center(), Align2::CENTER_CENTER, "Abrir Biblioteca", font(16.0), theme::bg());
        if response.clicked() {
            self.show_library = true;
        }
    }

    /// Fila de carátulas con el título encima y la barra de acción debajo.
    fn games_row(&mut self, ui: &mut egui::Ui, area: Rect, system: System, time: f64) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let margin = 64.0;
        let free = area.height();
        // La fila se encoge si el aviso o la instalación ocupan sitio.
        let card = (free - 190.0).clamp(150.0, CARD);
        let row_top = area.top() + 70.0;
        let selected = self.system_view.selected.min(self.games.len() - 1);

        // Desplazamiento: la selección avanza hasta ~40 % del ancho y luego
        // es la fila la que se mueve (como en las consolas).
        let step = card + GAP;
        let visible_w = area.width() - margin * 2.0;
        let max_scroll = (self.games.len() as f32 * step - GAP - visible_w).max(0.0);
        let target = (selected as f32 * step - visible_w * 0.4).clamp(0.0, max_scroll);
        let scroll = ctx.animate_value_with_time(egui::Id::unique("games-scroll"), target, 0.22);

        // Título del juego elegido.
        let game = self.games[selected].clone();
        let title = theme::elide(&painter, &game.title, &display(30.0), visible_w);
        painter.text(Pos2::new(area.left() + margin, area.top() + 26.0), Align2::LEFT_CENTER, title, display(30.0), theme::text());

        let clip = Rect::from_min_max(Pos2::new(area.left(), row_top - 24.0), Pos2::new(area.right(), row_top + card + 24.0));
        let row_painter = painter.with_clip_rect(clip);
        let palette = theme::palette(system);
        let mut to_launch = None;
        for (index, game) in self.games.iter().enumerate() {
            let x = area.left() + margin + index as f32 * step - scroll;
            if x > area.right() || x + card < area.left() {
                continue; // Solo se dibuja (y se piden carátulas de) lo visible.
            }
            let base = Rect::from_min_size(Pos2::new(x, row_top), Vec2::splat(card));
            let is_selected = index == selected;
            let t = ctx.animate_bool_with_time(egui::Id::unique(("game", game.id)), is_selected, 0.16);
            let rect = Rect::from_center_size(base.center(), base.size() * (1.0 + 0.06 * t));
            let response = ui.interact(base.intersect(clip), egui::Id::unique(("game-hit", game.id)), Sense::click());
            if response.clicked() {
                if is_selected {
                    to_launch = Some(game.clone());
                }
                self.system_view.selected = index;
            }
            if response.double_clicked() {
                to_launch = Some(game.clone());
            }

            theme::soft_shadow(&row_painter, rect, 18, 0.7 + 0.3 * t);
            if is_selected {
                theme::selection_glow(&row_painter, rect, 18.0, t, time);
            }
            match self.thumbnails.get(&ctx, game) {
                Some(texture) => {
                    let uv = theme::cover_uv(texture.resolution_vec2(), rect.size());
                    row_painter.rect_filled(rect, 18, theme::surface());
                    egui::Image::new((texture.id(), rect.size())).uv(uv).corner_radius(18).paint_at(ui, rect);
                }
                None => paint_placeholder(&row_painter, rect, &game.title, palette),
            }
            if !is_selected {
                row_painter.rect_filled(rect, 18, Color32::from_black_alpha(70));
            }
            if is_selected {
                theme::selection_ring(&row_painter, rect, 18.0, t, time);
            }
        }

        // Barra de acción.
        let bar_y = row_top + card + 44.0;
        let play = Rect::from_min_size(Pos2::new(area.left() + margin, bar_y), Vec2::new(210.0, 56.0));
        let installed = self.is_installed(system);
        let label = if installed { "Jugar" } else { "Instalar y jugar" };
        if theme::slanted_button(ui, play, label, egui::Id::unique("play"), true, self.session.is_none()).clicked() {
            to_launch = Some(game.clone());
        }
        let info_x = play.right() + 32.0;
        let path = std::path::Path::new(&game.path);
        let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let size = std::fs::metadata(path).map(|m| format_bytes(m.len())).unwrap_or_else(|_| "no encontrado".into());
        let details = theme::elide(&painter, &format!("{file}  ·  {size}"), &font(15.0), area.right() - info_x - margin);
        painter.text(Pos2::new(info_x, bar_y + 16.0), Align2::LEFT_CENTER, details, font(15.0), theme::text());
        let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let folder = theme::elide(&painter, &folder, &font(13.0), area.right() - info_x - margin);
        painter.text(Pos2::new(info_x, bar_y + 40.0), Align2::LEFT_CENTER, folder, font(13.0), theme::muted());

        if let Some(game) = to_launch {
            self.launch(&game);
        }
    }
}

/// Portada genérica mientras no hay carátula: degradado del sistema y el
/// título en grande, partido en líneas.
fn paint_placeholder(painter: &egui::Painter, rect: Rect, title: &str, palette: theme::Palette) {
    // Cada título tiene su propio matiz (derivado del nombre) para que la
    // fila no sea una sucesión de tarjetas idénticas.
    let hash = title.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let hue = egui::ecolor::Hsva::new((hash % 360) as f32 / 360.0, 0.55, 0.85, 1.0);
    let accent = Color32::from(hue);
    let top = theme::lerp_color(theme::lerp_color(palette.top, accent, 0.35), Color32::BLACK, 0.2);
    let bottom = theme::lerp_color(theme::lerp_color(palette.bottom, accent, 0.2), Color32::BLACK, 0.45);
    theme::gradient_rect(painter, rect, 18.0, top, bottom);
    let deco = painter.with_clip_rect(rect.shrink(1.0));
    // Inicial grande como marca de agua.
    let initial: String = title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    deco.text(rect.left_top() + Vec2::new(14.0, 2.0), Align2::LEFT_TOP, initial, display(rect.height() * 0.55), Color32::WHITE.gamma_multiply(0.10));
    deco.circle_stroke(Pos2::new(rect.right() - 12.0, rect.top() + 16.0), rect.width() * 0.32, Stroke::new(12.0, Color32::WHITE.gamma_multiply(0.05)));
    let size = (rect.width() * 0.11).clamp(15.0, 26.0);
    let galley = painter.layout(title.to_owned(), display(size), palette.ink, rect.width() - 36.0);
    let top = rect.bottom() - 20.0 - galley.size().y;
    painter.galley(Pos2::new(rect.left() + 18.0, top.max(rect.top() + 18.0)), galley, palette.ink);
}

fn format_bytes(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

/// Aviso informativo (BIOS, firmware…). Devuelve el borde inferior.
fn note_card(painter: &egui::Painter, rect: Rect, text: &str) -> f32 {
    let galley = painter.layout(text.to_owned(), font(14.0), theme::text(), rect.width() - 84.0);
    let height = galley.size().y + 32.0;
    let card = Rect::from_min_size(rect.min, Vec2::new(rect.width(), height));
    painter.rect_filled(card, 16, theme::surface());
    painter.rect_filled(Rect::from_min_size(card.min, Vec2::new(4.0, height)), egui::CornerRadius { nw: 16, sw: 16, ne: 0, se: 0 }, theme::WARN);
    let icon = Pos2::new(card.left() + 32.0, card.top() + 26.0);
    painter.circle_stroke(icon, 10.0, Stroke::new(1.8, theme::WARN));
    painter.text(icon, Align2::CENTER_CENTER, "i", font(13.0), theme::WARN);
    painter.galley(Pos2::new(card.left() + 58.0, card.top() + 16.0), galley, theme::text());
    card.bottom()
}
