//! Gestor de Juegos («Mis juegos»): carga directa de ROMs/ISOs/ZIPs (copiándolos
//! a la bóveda interna de Titanyx para que nunca dependan de la carpeta Descargas),
//! filtrado rápido por consola/título y eliminación segura sin exponer rutas.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use titanyx_launcher::{System, detect::clean_display_title};
use titanyx_library::GameEntry;

use super::home::system_title;
use super::system::{format_bytes, game_format_label};
use super::theme::{self, display, font};
use crate::nav::Nav;
use crate::{App, LibraryFocus};

impl App {
    pub fn library_modal(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        if navs.contains(&Nav::Back) {
            if self.library_view.confirm_delete.take().is_some() {
                self.library_view.confirm_btn = 0;
            } else {
                self.show_library = false;
            }
            return;
        }
        self.refresh_library_view();

        let mut filters: Vec<Option<System>> = vec![None];
        for sys in System::ALL {
            if self.count(sys) > 0 || self.library_view.system_filter == Some(sys) {
                filters.push(Some(sys));
            }
        }
        let game_count = self.library_view.games.len();
        if game_count == 0 {
            if matches!(self.library_view.focus, LibraryFocus::List(_)) {
                self.library_view.focus = LibraryFocus::Header(0);
            }
        } else if let LibraryFocus::List(idx) = &mut self.library_view.focus {
            *idx = (*idx).min(game_count - 1);
        }
        if let LibraryFocus::Filters(idx) = &mut self.library_view.focus {
            *idx = (*idx).min(filters.len().saturating_sub(1));
        }

        let mut action_load_files = false;
        let mut action_import_dir = false;
        let mut action_play: Option<GameEntry> = None;
        let mut action_delete: Option<GameEntry> = None;

        for nav in navs {
            match nav {
                Nav::PrevTab | Nav::NextTab => {
                    let cur = filters
                        .iter()
                        .position(|f| *f == self.library_view.system_filter)
                        .unwrap_or(0);
                    let next = if matches!(nav, Nav::NextTab) {
                        (cur + 1) % filters.len()
                    } else {
                        (cur + filters.len() - 1) % filters.len()
                    };
                    self.library_view.system_filter = filters[next];
                    self.library_view.confirm_delete = None;
                    self.library_view.confirm_btn = 0;
                    self.library_view.dirty = true;
                    self.refresh_library_view();
                }
                Nav::Up => match self.library_view.focus {
                    LibraryFocus::Header(_) => {}
                    LibraryFocus::Filters(_) => {
                        self.library_view.focus = LibraryFocus::Header(0);
                    }
                    LibraryFocus::List(0) => {
                        self.library_view.confirm_delete = None;
                        self.library_view.confirm_btn = 0;
                        let active = filters
                            .iter()
                            .position(|f| *f == self.library_view.system_filter)
                            .unwrap_or(0);
                        self.library_view.focus = LibraryFocus::Filters(active);
                    }
                    LibraryFocus::List(i) => {
                        self.library_view.confirm_delete = None;
                        self.library_view.confirm_btn = 0;
                        self.library_view.focus = LibraryFocus::List(i - 1);
                    }
                },
                Nav::Down => match self.library_view.focus {
                    LibraryFocus::Header(_) => {
                        let active = filters
                            .iter()
                            .position(|f| *f == self.library_view.system_filter)
                            .unwrap_or(0);
                        self.library_view.focus = LibraryFocus::Filters(active);
                    }
                    LibraryFocus::Filters(_) => {
                        if !self.library_view.games.is_empty() {
                            self.library_view.confirm_delete = None;
                            self.library_view.confirm_btn = 0;
                            self.library_view.focus = LibraryFocus::List(0);
                        }
                    }
                    LibraryFocus::List(i) => {
                        let len = self.library_view.games.len();
                        if i + 1 < len {
                            self.library_view.confirm_delete = None;
                            self.library_view.confirm_btn = 0;
                            self.library_view.focus = LibraryFocus::List(i + 1);
                        }
                    }
                },
                Nav::Left => match &mut self.library_view.focus {
                    LibraryFocus::Header(i) => *i = i.saturating_sub(1),
                    LibraryFocus::Filters(i) => *i = i.saturating_sub(1),
                    LibraryFocus::List(_) => {
                        self.library_view.confirm_btn = 0;
                    }
                },
                Nav::Right => match &mut self.library_view.focus {
                    LibraryFocus::Header(i) => *i = (*i + 1).min(2),
                    LibraryFocus::Filters(i) => {
                        *i = (*i + 1).min(filters.len().saturating_sub(1));
                    }
                    LibraryFocus::List(_) => {
                        self.library_view.confirm_btn = 1;
                    }
                },
                Nav::Confirm => match self.library_view.focus {
                    LibraryFocus::Header(0) => action_load_files = true,
                    LibraryFocus::Header(1) => action_import_dir = true,
                    LibraryFocus::Header(_) => self.show_library = false,
                    LibraryFocus::Filters(i) => {
                        if let Some(&f) = filters.get(i) {
                            self.library_view.system_filter = f;
                            self.library_view.confirm_delete = None;
                            self.library_view.confirm_btn = 0;
                            self.library_view.dirty = true;
                            self.refresh_library_view();
                        }
                    }
                    LibraryFocus::List(i) => {
                        if let Some(game) = self.library_view.games.get(i).cloned() {
                            if self.library_view.confirm_delete == Some(game.id) {
                                if self.library_view.confirm_btn == 0 {
                                    action_delete = Some(game);
                                } else {
                                    self.library_view.confirm_delete = None;
                                    self.library_view.confirm_btn = 0;
                                }
                            } else if self.library_view.confirm_btn == 0 {
                                action_play = Some(game);
                            } else {
                                self.library_view.confirm_delete = Some(game.id);
                                self.library_view.confirm_btn = 1;
                            }
                        }
                    }
                },
                Nav::Secondary => {
                    if let LibraryFocus::List(i) = self.library_view.focus {
                        if let Some(game) = self.library_view.games.get(i).cloned() {
                            if self.library_view.confirm_delete == Some(game.id) {
                                action_delete = Some(game);
                            } else {
                                self.library_view.confirm_delete = Some(game.id);
                                self.library_view.confirm_btn = 1;
                            }
                        }
                    }
                }
                Nav::Back => {}
            }
        }
        let scrolled_by_nav = navs.iter().any(|n| matches!(n, Nav::Up | Nav::Down));

        let ctx = ui.ctx().clone();
        let time = ui.input(|i| i.time);
        let modal = egui::Modal::new(egui::Id::unique("library-game-manager")).frame(
            egui::Frame::NONE
                .fill(theme::surface())
                .corner_radius(26)
                .inner_margin(28)
                .stroke(Stroke::new(1.0, theme::line())),
        );

        let response = modal.show(&ctx, |ui| {
            ui.set_width(780.0);

            // Cabecera: título, resumen de almacenamiento y acciones principales.
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Mis juegos").font(display(28.0)).color(theme::text()));
                    let total = self.total_games();
                    let storage = format_bytes(self.library_view.storage_bytes);
                    let summary = match total {
                        0 => "Sin juegos guardados todavía".to_owned(),
                        1 => format!("1 juego  ·  {storage} guardados en Titanyx"),
                        n => format!("{n} juegos  ·  {storage} guardados en Titanyx"),
                    };
                    ui.label(RichText::new(summary).font(font(13.5)).color(theme::accent()));
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if modal_pill(
                        ui,
                        "Cerrar",
                        PillKind::Quiet,
                        self.library_view.focus == LibraryFocus::Header(2),
                        egui::Id::unique("lib-close"),
                    ) {
                        self.show_library = false;
                    }
                    ui.add_space(4.0);
                    if modal_pill(
                        ui,
                        "Importar carpeta…",
                        PillKind::Secondary,
                        self.library_view.focus == LibraryFocus::Header(1),
                        egui::Id::unique("lib-imp-dir"),
                    ) {
                        action_import_dir = true;
                    }
                    ui.add_space(4.0);
                    if modal_pill(
                        ui,
                        "+ Cargar juego…",
                        PillKind::Primary,
                        self.library_view.focus == LibraryFocus::Header(0),
                        egui::Id::unique("lib-load-rom"),
                    ) {
                        action_load_files = true;
                    }
                });
            });

            ui.add_space(6.0);
            ui.label(
                RichText::new("Cada juego cargado se copia y protege dentro de Titanyx: puedes vaciar tu carpeta Descargas sin que se borre.")
                    .font(font(13.0))
                    .color(theme::muted()),
            );

            // Barra de progreso en vivo cuando se están copiando o descomprimiendo juegos.
            let snap = self.vault.snapshot();
            if snap.busy {
                ui.add_space(10.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, 14, theme::surface_hi());
                p.rect_stroke(rect, 14, Stroke::new(1.0, theme::accent().gamma_multiply(0.5)), egui::StrokeKind::Inside);
                let txt = theme::elide(p, &snap.progress_text, &font(13.5), rect.width() - 32.0);
                p.text(Pos2::new(rect.left() + 16.0, rect.top() + 16.0), Align2::LEFT_CENTER, txt, font(13.5), theme::text());
                let bar = Rect::from_min_size(Pos2::new(rect.left() + 16.0, rect.bottom() - 16.0), Vec2::new(rect.width() - 32.0, 6.0));
                theme::progress_bar(p, bar, snap.fraction, time);
            }

            ui.add_space(14.0);

            // Barra de búsqueda + chips de filtro por consola.
            let (search_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
            ui.painter().rect_filled(search_rect, 19, theme::bg());
            ui.painter().rect_stroke(search_rect, 19, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
            let prev_q = self.library_view.query.clone();
            ui.scope_builder(egui::UiBuilder::new().max_rect(search_rect.shrink2(Vec2::new(16.0, 7.0))), |ui| {
                ui.add_sized(
                    ui.available_size(),
                    egui::TextEdit::singleline(&mut self.library_view.query)
                        .frame(egui::Frame::NONE)
                        .font(font(14.5))
                        .text_color(theme::text())
                        .hint_text("Filtrar juegos instalados por título…"),
                );
            });
            if self.library_view.query != prev_q {
                self.library_view.dirty = true;
                self.library_view.confirm_delete = None;
                self.refresh_library_view();
            }

            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                for (chip_idx, filter) in filters.iter().enumerate() {
                    let focused = self.library_view.focus == LibraryFocus::Filters(chip_idx);
                    match filter {
                        None => {
                            let all_active = self.library_view.system_filter.is_none();
                            if filter_chip(ui, &format!("Todas ({})", self.total_games()), all_active, focused, None) {
                                self.library_view.system_filter = None;
                                self.library_view.confirm_delete = None;
                                self.library_view.confirm_btn = 0;
                                self.library_view.dirty = true;
                                self.refresh_library_view();
                            }
                        }
                        Some(sys) => {
                            let count = self.count(*sys);
                            let active = self.library_view.system_filter == Some(*sys);
                            let label = format!("{} ({count})", sys.label());
                            if filter_chip(ui, &label, active, focused, Some(theme::palette(*sys).top)) {
                                self.library_view.system_filter = Some(*sys);
                                self.library_view.confirm_delete = None;
                                self.library_view.confirm_btn = 0;
                                self.library_view.dirty = true;
                                self.refresh_library_view();
                            }
                        }
                    }
                }
            });

            ui.add_space(12.0);

            // Lista virtualizada de juegos (sin rutas expuestas).
            if self.library_view.games.is_empty() {
                let (empty_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 190.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(empty_rect, 18, theme::bg().gamma_multiply(0.6));
                p.rect_stroke(empty_rect, 18, Stroke::new(1.0, theme::line()), egui::StrokeKind::Inside);
                let msg = if self.total_games() == 0 {
                    "Todavía no has cargado ningún juego"
                } else {
                    "Ningún juego coincide con el filtro actual"
                };
                p.text(empty_rect.center() - Vec2::new(0.0, 14.0), Align2::CENTER_CENTER, msg, font(17.0), theme::text());
                p.text(
                    empty_rect.center() + Vec2::new(0.0, 16.0),
                    Align2::CENTER_CENTER,
                    "Pulsa «+ Cargar juego…» para seleccionar tu ROM, ISO o ZIP.",
                    font(13.5),
                    theme::muted(),
                );
            } else {
                let row_h = 64.0;
                let count = self.library_view.games.len();
                let confirm_id = self.library_view.confirm_delete;
                let mut next_confirm = confirm_id;

                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .auto_shrink([false, true])
                    .show_rows(ui, row_h + 6.0, count, |ui, range| {
                        for idx in range {
                            let Some(game) = self.library_view.games.get(idx).cloned() else { continue };
                            let row_focused = self.library_view.focus == LibraryFocus::List(idx);
                            let (row_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
                            if row_focused && scrolled_by_nav {
                                ui.scroll_to_rect(row_rect, None);
                            }
                            let p = ui.painter().clone();
                            p.rect_filled(row_rect, 14, if row_focused { theme::surface_hi().gamma_multiply(1.15) } else { theme::surface_hi() });
                            let stroke = if row_focused {
                                Stroke::new(1.8, theme::accent())
                            } else {
                                Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.06))
                            };
                            p.rect_stroke(row_rect, 14, stroke, egui::StrokeKind::Inside);

                            let sys = System::from_id(&game.system);
                            let sys_color = sys.map_or(theme::accent(), |s| theme::palette(s).top);
                            let sys_short: &str = sys.map_or(game.system.as_str(), |s| s.label());

                            // Carátula del juego (o tarjeta con sigla de consola mientras carga).
                            let thumb_rect = Rect::from_min_size(
                                Pos2::new(row_rect.left() + 12.0, row_rect.center().y - 24.0),
                                Vec2::new(46.0, 48.0),
                            );
                            if let Some(texture) = self.thumbnails.get(&ctx, &game) {
                                let uv = theme::cover_uv(texture.resolution_vec2(), thumb_rect.size());
                                p.rect_filled(thumb_rect, 9, theme::bg());
                                p.add(
                                    egui::epaint::RectShape::filled(thumb_rect, 9, Color32::WHITE)
                                        .with_texture(texture.id(), uv),
                                );
                                p.rect_stroke(
                                    thumb_rect,
                                    9,
                                    Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.14)),
                                    egui::StrokeKind::Inside,
                                );
                            } else {
                                p.rect_filled(thumb_rect, 9, sys_color.gamma_multiply(0.24));
                                p.rect_stroke(thumb_rect, 9, Stroke::new(1.0, sys_color.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                                let short_elided = theme::elide(&p, sys_short, &font(11.5), 40.0);
                                p.text(thumb_rect.center(), Align2::CENTER_CENTER, short_elided, font(11.5), theme::text());
                            }

                            // Botones a la derecha
                            let is_confirming = confirm_id == Some(game.id);
                            let buttons_left = if is_confirming {
                                let no_rect = Rect::from_min_size(
                                    Pos2::new(row_rect.right() - 14.0 - 74.0, row_rect.center().y - 16.0),
                                    Vec2::new(74.0, 32.0),
                                );
                                let no_focused = row_focused && self.library_view.confirm_btn == 1;
                                if row_btn(ui, &p, no_rect, "Cancelar", PillKind::Quiet, no_focused, egui::Id::unique(("lib-no", game.id))) {
                                    next_confirm = None;
                                    self.library_view.confirm_btn = 0;
                                }
                                let yes_rect = Rect::from_min_size(
                                    Pos2::new(no_rect.left() - 8.0 - 98.0, row_rect.center().y - 16.0),
                                    Vec2::new(98.0, 32.0),
                                );
                                let yes_focused = row_focused && self.library_view.confirm_btn == 0;
                                if row_btn(ui, &p, yes_rect, "Confirmar", PillKind::Danger, yes_focused, egui::Id::unique(("lib-yes", game.id))) {
                                    action_delete = Some(game.clone());
                                }
                                yes_rect.left() - 14.0
                            } else {
                                let del_rect = Rect::from_min_size(
                                    Pos2::new(row_rect.right() - 14.0 - 86.0, row_rect.center().y - 16.0),
                                    Vec2::new(86.0, 32.0),
                                );
                                let del_focused = row_focused && self.library_view.confirm_btn == 1;
                                if row_btn(ui, &p, del_rect, "Eliminar", PillKind::DangerOutline, del_focused, egui::Id::unique(("lib-del", game.id))) {
                                    next_confirm = Some(game.id);
                                    self.library_view.confirm_btn = 1;
                                }
                                let play_rect = Rect::from_min_size(
                                    Pos2::new(del_rect.left() - 8.0 - 78.0, row_rect.center().y - 16.0),
                                    Vec2::new(78.0, 32.0),
                                );
                                let play_focused = row_focused && self.library_view.confirm_btn == 0;
                                if row_btn(ui, &p, play_rect, "Jugar", PillKind::Primary, play_focused, egui::Id::unique(("lib-play", game.id))) {
                                    action_play = Some(game.clone());
                                }
                                play_rect.left() - 14.0
                            };

                            // Título limpio y metadatos (formato + tamaño + consola, cero rutas)
                            let text_x = thumb_rect.right() + 14.0;
                            let max_text_w = (buttons_left - text_x).max(60.0);
                            let display_name = clean_display_title(&game.title, &game.system);
                            let clean_title = theme::elide(&p, &display_name, &font(15.5), max_text_w);
                            p.text(Pos2::new(text_x, row_rect.top() + 21.0), Align2::LEFT_CENTER, clean_title, font(15.5), theme::text());

                            let fmt = game_format_label(&game.path);
                            let sys_full: &str = sys.map_or(game.system.as_str(), |s| system_title(s));
                            let meta = format!("{sys_full}  ·  {fmt}  ·  {}", format_bytes(game.size));
                            let clean_meta = theme::elide(&p, &meta, &font(12.5), max_text_w);
                            p.text(Pos2::new(text_x, row_rect.bottom() - 18.0), Align2::LEFT_CENTER, clean_meta, font(12.5), theme::muted());

                            ui.add_space(6.0);
                        }
                    });

                self.library_view.confirm_delete = next_confirm;
            }
        });

        if response.should_close() {
            self.show_library = false;
        }

        if action_load_files {
            let hint = self.library_view.system_filter;
            self.import_games_dialog(hint);
        }
        if action_import_dir {
            let hint = self.library_view.system_filter;
            self.import_folder_dialog(hint);
        }
        if let Some(game) = action_delete {
            self.delete_game(&game);
            self.refresh_library_view();
        }
        if let Some(game) = action_play {
            self.show_library = false;
            if let Some(sys) = System::from_id(&game.system) {
                self.open_system(sys);
                if let Some(pos) = self.games.iter().position(|g| g.id == game.id) {
                    self.system_view.selected = pos;
                }
            }
            self.launch(&game);
        }
    }
}

#[derive(Clone, Copy)]
enum PillKind {
    Primary,
    Secondary,
    Quiet,
    Danger,
    DangerOutline,
}

fn modal_pill(ui: &mut egui::Ui, label: &str, kind: PillKind, focused: bool, id: egui::Id) -> bool {
    let w = (label.chars().count() as f32 * 8.2 + 28.0).max(84.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::hover());
    let p = ui.painter().clone();
    row_btn(ui, &p, rect, label, kind, focused, id)
}

fn row_btn(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    kind: PillKind,
    focused: bool,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let radius = (rect.height() / 2.0) as u8;
    match kind {
        PillKind::Primary => {
            theme::gradient_rect(
                painter,
                rect,
                f32::from(radius),
                theme::lerp_color(theme::accent(), Color32::WHITE, 0.12 * hover),
                theme::accent_deep(),
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font(13.5),
                theme::bg(),
            );
        }
        PillKind::Secondary => {
            painter.rect_filled(
                rect,
                radius,
                theme::lerp_color(theme::bg(), theme::surface_hi(), hover),
            );
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, theme::accent().gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font(13.5),
                theme::text(),
            );
        }
        PillKind::Quiet => {
            painter.rect_filled(
                rect,
                radius,
                theme::lerp_color(theme::bg(), theme::surface_hi(), hover),
            );
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, theme::line()),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font(13.5),
                theme::muted(),
            );
        }
        PillKind::Danger => {
            painter.rect_filled(
                rect,
                radius,
                theme::lerp_color(theme::DANGER, Color32::WHITE, 0.14 * hover),
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font(13.5),
                Color32::WHITE,
            );
        }
        PillKind::DangerOutline => {
            painter.rect_filled(
                rect,
                radius,
                theme::lerp_color(theme::bg(), theme::surface_hi(), hover),
            );
            let border = theme::lerp_color(theme::line(), theme::DANGER, 0.65 * hover);
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, border),
                egui::StrokeKind::Inside,
            );
            let txt = theme::lerp_color(theme::muted(), theme::DANGER, 0.75 * hover);
            painter.text(rect.center(), Align2::CENTER_CENTER, label, font(13.0), txt);
        }
    }
    if focused {
        painter.rect_stroke(
            rect.expand(2.0),
            radius.saturating_add(2),
            Stroke::new(2.0, Color32::WHITE.gamma_multiply(0.92)),
            egui::StrokeKind::Inside,
        );
    }
    resp.clicked()
}

fn filter_chip(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    focused: bool,
    tint: Option<Color32>,
) -> bool {
    let w = (label.chars().count() as f32 * 7.8 + 24.0).max(62.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let p = ui.painter();
    let accent = tint.unwrap_or_else(theme::accent);
    if active {
        p.rect_filled(rect, 14, accent.gamma_multiply(0.26));
        p.rect_stroke(
            rect,
            14,
            Stroke::new(
                if focused { 2.0 } else { 1.2 },
                if focused { Color32::WHITE } else { accent },
            ),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(12.5),
            theme::text(),
        );
    } else {
        p.rect_filled(
            rect,
            14,
            theme::lerp_color(theme::bg(), theme::surface_hi(), hover),
        );
        p.rect_stroke(
            rect,
            14,
            Stroke::new(
                if focused { 2.0 } else { 1.0 },
                if focused {
                    theme::accent()
                } else {
                    theme::line()
                },
            ),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(12.5),
            theme::muted(),
        );
    }
    resp.clicked()
}
