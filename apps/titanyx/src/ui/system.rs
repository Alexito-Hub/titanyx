//! Pantalla de un sistema, estilo consola: fila grande de carátulas con el
//! título del juego elegido encima y una barra de acción limpia debajo
//! («Jugar», metadatos de formato/tamaño sin rutas y «Eliminar» con confirmación).

use titanyx_launcher::{System, detect::clean_display_title};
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
            match nav {
                Nav::Back => {
                    if self.system_view.confirm_delete.take().is_none() {
                        return self.go_home();
                    }
                }
                Nav::Left => {
                    self.system_view.selected = self.system_view.selected.saturating_sub(1);
                    self.system_view.confirm_delete = None;
                }
                Nav::Right => {
                    self.system_view.selected = (self.system_view.selected + 1).min(last);
                    self.system_view.confirm_delete = None;
                }
                Nav::Secondary => {
                    if let Some(game) = self.games.get(self.system_view.selected).cloned() {
                        if self.system_view.confirm_delete == Some(game.id) {
                            self.delete_game(&game);
                        } else {
                            self.system_view.confirm_delete = Some(game.id);
                        }
                    }
                }
                Nav::Confirm => {
                    if let Some(InstallState::Failed(_)) = self.installs.state(system.package()) {
                        self.installs.request(system.package());
                    } else if let Some(game) = self.games.get(self.system_view.selected).cloned() {
                        self.system_view.confirm_delete = None;
                        self.launch(&game);
                    } else {
                        self.import_games_dialog(Some(system));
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

        // Cabecera: volver, fabricante y nombre del sistema; acciones limpias a la derecha.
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

        let mut right_edge = area.right() - 56.0;
        if let Some(first_local) = self.installed_local_plugins.first().cloned() {
            let btn = Rect::from_min_size(Pos2::new(right_edge - 154.0, back_center.y - 19.0), Vec2::new(154.0, 38.0));
            if header_pill(ui, &painter, btn, "Buscar juegos…", true, egui::Id::unique("sys-search-plugin")) {
                self.open_local_plugin(first_local.manifest.id, Some(system));
                return;
            }
            right_edge = btn.left() - 10.0;
        }
        let load_btn = Rect::from_min_size(Pos2::new(right_edge - 148.0, back_center.y - 19.0), Vec2::new(148.0, 38.0));
        if header_pill(ui, &painter, load_btn, "+ Cargar juego", false, egui::Id::unique("sys-load-game")) {
            self.import_games_dialog(Some(system));
        }
        let mut counter_right = load_btn.left() - 18.0;
        if system == System::Ps2 && !self.has_ps2_bios() {
            let bios_btn = Rect::from_min_size(Pos2::new(load_btn.left() - 146.0, back_center.y - 19.0), Vec2::new(136.0, 38.0));
            if header_pill(ui, &painter, bios_btn, "+ Cargar BIOS", true, egui::Id::unique("sys-load-ps2-bios")) {
                self.install_ps2_bios_dialog();
            }
            counter_right = bios_btn.left() - 18.0;
        }

        let games = self.games.len();
        let counter = if games == 0 {
            engine_name(system)
        } else {
            format!("{} / {games}  ·  {}", self.system_view.selected + 1, engine_name(system))
        };
        painter.text(Pos2::new(counter_right, back_center.y), Align2::RIGHT_CENTER, counter, font(15.0), theme::muted());

        let mut y = area.top() + 110.0;
        if !self.is_installed(system) {
            y = self.install_card(ui, system, Rect::from_min_size(Pos2::new(area.left() + 56.0, y), Vec2::new(area.width() - 112.0, 92.0)), time);
            y += 14.0;
        }
        let vault_snap = self.vault.snapshot();
        if vault_snap.busy {
            y = vault_progress_card(&painter, Rect::from_min_size(Pos2::new(area.left() + 56.0, y), Vec2::new(area.width() - 112.0, 68.0)), &vault_snap.progress_text, vault_snap.fraction, time);
            y += 14.0;
        } else if system == System::Ps2 && self.has_ps2_bios() {
            // BIOS de PS2 ya instalada: no mostrar el aviso amarillo de requisito.
        } else if let Some(note) = system.user_requirement() {
            let text = if system == System::Ps2 && !self.installed_local_plugins.is_empty() {
                "PS2 necesita una BIOS (p. ej. SCPH-70012.bin o .zip). Cárgalo con «+ Cargar BIOS» o descárgala en 1 clic en «Buscar juegos…»."
            } else {
                note
            };
            y = note_card(&painter, Rect::from_min_size(Pos2::new(area.left() + 56.0, y), Vec2::new(area.width() - 112.0, 0.0)), text);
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
                    titanyx_installer::Progress::Downloading { done, total: Some(total) } if total > 0 => {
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
        let (title, body) = if self.scanning {
            ("Actualizando biblioteca…", self.scan_status.clone())
        } else {
            (
                "Sin juegos en esta consola",
                format!(
                    "Carga un juego de {} desde tu PC: Titanyx guardará su propia copia para que nunca se pierda.",
                    system_title(system)
                ),
            )
        };
        painter.text(center, Align2::CENTER_CENTER, title, font(24.0), theme::text());
        painter.text(center + Vec2::new(0.0, 36.0), Align2::CENTER_CENTER, body, font(15.0), theme::muted());

        if let Some(first_local) = self.installed_local_plugins.first().cloned() {
            let left_btn = Rect::from_center_size(center + Vec2::new(-122.0, 96.0), Vec2::new(224.0, 48.0));
            let resp_load = ui.interact(left_btn, egui::Id::unique("empty-load-game"), Sense::click());
            let hover_load = ui.ctx().animate_bool_with_time(resp_load.id, resp_load.hovered(), 0.12);
            theme::gradient_rect(
                &painter,
                left_btn,
                24.0,
                theme::lerp_color(theme::accent(), Color32::WHITE, 0.1 * hover_load),
                theme::accent_deep(),
            );
            painter.text(left_btn.center(), Align2::CENTER_CENTER, "+ Cargar juego…", font(16.0), theme::bg());
            if resp_load.clicked() {
                self.import_games_dialog(Some(system));
            }

            let right_btn = Rect::from_center_size(center + Vec2::new(122.0, 96.0), Vec2::new(224.0, 48.0));
            let resp_src = ui.interact(right_btn, egui::Id::unique("empty-search-plugin"), Sense::click());
            let hover_src = ui.ctx().animate_bool_with_time(resp_src.id, resp_src.hovered(), 0.12);
            painter.rect_filled(right_btn, 24, theme::lerp_color(theme::surface_hi(), theme::line(), hover_src));
            painter.rect_stroke(right_btn, 24, Stroke::new(1.0, theme::accent().gamma_multiply(0.5)), egui::StrokeKind::Inside);
            painter.text(right_btn.center(), Align2::CENTER_CENTER, "Buscar juegos…", font(16.0), theme::text());
            if resp_src.clicked() {
                self.open_local_plugin(first_local.manifest.id, Some(system));
            }
        } else {
            let button = Rect::from_center_size(center + Vec2::new(0.0, 96.0), Vec2::new(230.0, 48.0));
            let response = ui.interact(button, egui::Id::unique("empty-load-only"), Sense::click());
            let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
            theme::gradient_rect(&painter, button, 24.0, theme::lerp_color(theme::accent(), Color32::WHITE, 0.1 * hover), theme::accent_deep());
            painter.text(button.center(), Align2::CENTER_CENTER, "+ Cargar juego…", font(16.0), theme::bg());
            if response.clicked() {
                self.import_games_dialog(Some(system));
            }
        }
    }

    /// Fila de carátulas con el título encima y la barra de acción limpia debajo.
    fn games_row(&mut self, ui: &mut egui::Ui, area: Rect, system: System, time: f64) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let margin = 64.0;
        let free = area.height();
        let card = (free - 190.0).clamp(150.0, CARD);
        let row_top = area.top() + 70.0;
        let selected = self.system_view.selected.min(self.games.len() - 1);

        let step = card + GAP;
        let visible_w = area.width() - margin * 2.0;
        let max_scroll = (self.games.len() as f32 * step - GAP - visible_w).max(0.0);
        let target = (selected as f32 * step - visible_w * 0.4).clamp(0.0, max_scroll);
        let scroll = ctx.animate_value_with_time(egui::Id::unique("games-scroll"), target, 0.22);

        let game = self.games[selected].clone();
        let display_title = clean_display_title(&game.title, &game.system);
        let title = theme::elide(&painter, &display_title, &display(30.0), visible_w);
        painter.text(Pos2::new(area.left() + margin, area.top() + 26.0), Align2::LEFT_CENTER, title, display(30.0), theme::text());

        let clip = Rect::from_min_max(Pos2::new(area.left(), row_top - 24.0), Pos2::new(area.right(), row_top + card + 24.0));
        let row_painter = painter.with_clip_rect(clip);
        let palette = theme::palette(system);
        let mut to_launch = None;
        for (index, item) in self.games.iter().enumerate() {
            let x = area.left() + margin + index as f32 * step - scroll;
            if x > area.right() || x + card < area.left() {
                continue;
            }
            let base = Rect::from_min_size(Pos2::new(x, row_top), Vec2::splat(card));
            let is_selected = index == selected;
            let t = ctx.animate_bool_with_time(egui::Id::unique(("game", item.id)), is_selected, 0.16);
            let rect = Rect::from_center_size(base.center(), base.size() * (1.0 + 0.06 * t));
            let response = ui.interact(base.intersect(clip), egui::Id::unique(("game-hit", item.id)), Sense::click());
            if response.clicked() {
                if is_selected {
                    to_launch = Some(item.clone());
                } else {
                    self.system_view.selected = index;
                    self.system_view.confirm_delete = None;
                }
            }
            if response.double_clicked() {
                to_launch = Some(item.clone());
            }

            theme::soft_shadow(&row_painter, rect, 18, 0.7 + 0.3 * t);
            if is_selected {
                theme::selection_glow(&row_painter, rect, 18.0, t, time);
            }
            match self.thumbnails.get(&ctx, item) {
                Some(texture) => {
                    let uv = theme::cover_uv(texture.resolution_vec2(), rect.size());
                    row_painter.rect_filled(rect, 18, theme::surface());
                    egui::Image::new((texture.id(), rect.size())).uv(uv).corner_radius(18).paint_at(ui, rect);
                }
                None => {
                    let placeholder_title = clean_display_title(&item.title, &item.system);
                    paint_placeholder(&row_painter, rect, &placeholder_title, palette);
                }
            }
            if !is_selected {
                row_painter.rect_filled(rect, 18, Color32::from_black_alpha(70));
            }
            if is_selected {
                theme::selection_ring(&row_painter, rect, 18.0, t, time);
            }
        }

        // Barra de acción inferior (sin rutas de sistema de archivos).
        let bar_y = row_top + card + 44.0;
        let installed = self.is_installed(system);
        let (has_auto_state, has_srm) = self.cached_game_save_status(system, &game);
        let is_libretro = matches!(system.backend(), titanyx_launcher::Backend::Libretro { .. });
        let mut launch_fresh = false;

        let play = Rect::from_min_size(Pos2::new(area.left() + margin, bar_y), Vec2::new(210.0, 56.0));
        let label = if !installed {
            "Instalar y jugar"
        } else if has_auto_state {
            "Continuar"
        } else {
            "Jugar"
        };
        if theme::slanted_button(ui, play, label, egui::Id::unique("play"), true, self.session.is_none()).clicked() {
            to_launch = Some(game.clone());
        }

        let mut info_x = play.right() + 26.0;
        if installed && has_auto_state && self.session.is_none() {
            let fresh_rect = Rect::from_min_size(Pos2::new(play.right() + 14.0, bar_y + 9.0), Vec2::new(144.0, 38.0));
            if header_pill(ui, &painter, fresh_rect, "Desde el inicio", false, egui::Id::unique("sys-launch-fresh")) {
                launch_fresh = true;
            }
            info_x = fresh_rect.right() + 22.0;
        }

        // Botones de gestión/eliminación a la derecha de la barra.
        let right_x = area.right() - margin;
        let mut to_delete = false;
        let actions_left = if self.system_view.confirm_delete == Some(game.id) {
            let cancel_rect = Rect::from_min_size(Pos2::new(right_x - 104.0, bar_y + 9.0), Vec2::new(104.0, 38.0));
            if action_pill(ui, &painter, cancel_rect, "Cancelar", false, egui::Id::unique("sys-del-cancel")) {
                self.system_view.confirm_delete = None;
            }
            let confirm_rect = Rect::from_min_size(Pos2::new(cancel_rect.left() - 134.0, bar_y + 9.0), Vec2::new(124.0, 38.0));
            if action_pill(ui, &painter, confirm_rect, "Confirmar", true, egui::Id::unique("sys-del-confirm")) {
                to_delete = true;
            }
            painter.text(
                Pos2::new(confirm_rect.left() - 14.0, bar_y + 28.0),
                Align2::RIGHT_CENTER,
                "¿Eliminar este juego?",
                font(14.0),
                theme::DANGER,
            );
            confirm_rect.left() - 180.0
        } else {
            let del_rect = Rect::from_min_size(Pos2::new(right_x - 122.0, bar_y + 9.0), Vec2::new(122.0, 38.0));
            if action_pill(ui, &painter, del_rect, "Eliminar", false, egui::Id::unique("sys-del-btn")) {
                self.system_view.confirm_delete = Some(game.id);
            }
            del_rect.left() - 24.0
        };

        // Metadatos limpios estilo consola (formato + tamaño + estado de guardado, cero rutas).
        let avail_info = (actions_left - info_x).max(80.0);
        let fmt_badge = game_format_label(&game.path);
        let badge_w = (fmt_badge.len() as f32 * 8.5 + 20.0).max(46.0);
        let badge_rect = Rect::from_min_size(Pos2::new(info_x, bar_y + 5.0), Vec2::new(badge_w, 24.0));
        painter.rect_filled(badge_rect, 8, palette.top.gamma_multiply(0.22));
        painter.rect_stroke(badge_rect, 8, Stroke::new(1.0, palette.top.gamma_multiply(0.65)), egui::StrokeKind::Inside);
        painter.text(badge_rect.center(), Align2::CENTER_CENTER, &fmt_badge, font(12.0), theme::text());

        let size_str = format_bytes(game.size);
        let summary = theme::elide(
            &painter,
            &format!("{size_str}  ·  {}", system_title(system)),
            &font(15.0),
            (avail_info - badge_w - 12.0).max(40.0),
        );
        painter.text(
            Pos2::new(badge_rect.right() + 12.0, badge_rect.center().y),
            Align2::LEFT_CENTER,
            summary,
            font(15.0),
            theme::text(),
        );

        let save_hint = if is_libretro {
            if has_auto_state || has_srm {
                "Progreso guardado  ·  F pantalla completa  ·  F5 guardar / F7 cargar"
            } else {
                "Guardado automático activo  ·  F pantalla completa  ·  F5 guardar / F7 cargar"
            }
        } else if has_auto_state {
            "Progreso guardado (Continuar disponible)  ·  F pantalla completa"
        } else {
            "Progreso automático y Memory Card activos  ·  F pantalla completa"
        };
        let sub = theme::elide(&painter, save_hint, &font(13.0), avail_info);
        let sub_color = if has_auto_state || has_srm { theme::accent() } else { theme::muted() };
        painter.text(Pos2::new(info_x, bar_y + 41.0), Align2::LEFT_CENTER, sub, font(13.0), sub_color);

        if to_delete {
            self.delete_game(&game);
        } else if launch_fresh {
            self.launch_mode(&game, false);
        } else if let Some(game) = to_launch {
            self.launch(&game);
        }
    }
}

pub fn game_format_label(path: &str) -> String {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| match e.to_ascii_lowercase().as_str() {
            "cue" => "CUE / BIN".to_owned(),
            "smc" | "sfc" => "SNES ROM".to_owned(),
            other => other.to_ascii_uppercase(),
        })
        .unwrap_or_else(|| "ROM".to_owned())
}

pub fn format_bytes(bytes: u64) -> String {
    match bytes {
        0 => "—".to_owned(),
        b if b >= 1 << 30 => format!("{:.2} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

fn header_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    accent_border: bool,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    painter.rect_filled(rect, 19, theme::lerp_color(theme::surface(), theme::surface_hi(), hover));
    let border = if accent_border {
        theme::accent().gamma_multiply(0.65)
    } else {
        theme::lerp_color(theme::line(), theme::accent(), 0.5 * hover)
    };
    painter.rect_stroke(rect, 19, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font(14.0), theme::text());
    resp.clicked()
}

fn action_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    danger_solid: bool,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    if danger_solid {
        let fill = theme::lerp_color(theme::DANGER, Color32::WHITE, 0.12 * hover);
        painter.rect_filled(rect, 19, fill);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font(14.0), Color32::WHITE);
    } else {
        let fill = theme::lerp_color(theme::surface(), theme::surface_hi(), hover);
        painter.rect_filled(rect, 19, fill);
        let stroke_col = theme::lerp_color(theme::line(), theme::DANGER, 0.55 * hover);
        painter.rect_stroke(rect, 19, Stroke::new(1.0, stroke_col), egui::StrokeKind::Inside);
        let text_col = theme::lerp_color(theme::muted(), theme::text(), hover);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font(14.0), text_col);
    }
    resp.clicked()
}

fn vault_progress_card(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    fraction: Option<f32>,
    time: f64,
) -> f32 {
    painter.rect_filled(rect, 18, theme::surface());
    painter.rect_stroke(rect, 18, Stroke::new(1.0, theme::accent().gamma_multiply(0.45)), egui::StrokeKind::Inside);
    let left = rect.left() + 22.0;
    let label = theme::elide(painter, text, &font(15.0), rect.width() - 44.0);
    painter.text(Pos2::new(left, rect.top() + 16.0), Align2::LEFT_TOP, label, font(15.0), theme::text());
    let bar = Rect::from_min_size(Pos2::new(left, rect.bottom() - 20.0), Vec2::new(rect.width() - 44.0, 7.0));
    theme::progress_bar(painter, bar, fraction, time);
    rect.bottom()
}

fn paint_placeholder(painter: &egui::Painter, rect: Rect, title: &str, palette: theme::Palette) {
    let hash = title.bytes().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let hue = egui::ecolor::Hsva::new((hash % 360) as f32 / 360.0, 0.55, 0.85, 1.0);
    let accent = Color32::from(hue);
    let top = theme::lerp_color(theme::lerp_color(palette.top, accent, 0.35), Color32::BLACK, 0.2);
    let bottom = theme::lerp_color(theme::lerp_color(palette.bottom, accent, 0.2), Color32::BLACK, 0.45);
    theme::gradient_rect(painter, rect, 18.0, top, bottom);
    let deco = painter.with_clip_rect(rect.shrink(1.0));
    let initial: String = title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
    deco.text(rect.left_top() + Vec2::new(14.0, 2.0), Align2::LEFT_TOP, initial, display(rect.height() * 0.55), Color32::WHITE.gamma_multiply(0.10));
    deco.circle_stroke(Pos2::new(rect.right() - 12.0, rect.top() + 16.0), rect.width() * 0.32, Stroke::new(12.0, Color32::WHITE.gamma_multiply(0.05)));
    let size = (rect.width() * 0.11).clamp(15.0, 26.0);
    let galley = painter.layout(title.to_owned(), display(size), palette.ink, rect.width() - 36.0);
    let top = rect.bottom() - 20.0 - galley.size().y;
    painter.galley(Pos2::new(rect.left() + 18.0, top.max(rect.top() + 18.0)), galley, palette.ink);
}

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
