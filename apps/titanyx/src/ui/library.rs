//! «Todos los juegos»: las portadas de toda la biblioteca, con buscador y
//! filtro por consola. Elegir una abre su escena, donde se juega o se elimina.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use titanyx_launcher::System;

use super::home::system_title;
use super::scene::{self, Face};
use super::system::{format_bytes, header_pill};
use super::theme::{self, display, font};
use crate::nav::Nav;
use crate::{App, LibraryFocus};

const COVER: Vec2 = Vec2::new(138.0, 184.0);
const CELL: Vec2 = Vec2::new(176.0, 256.0);
const MARGIN: f32 = 60.0;
const HEADER_BUTTONS: usize = 3;

impl App {
    pub fn library_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        self.refresh_library_view();
        let area = ui.max_rect();
        let columns = (((area.width() - MARGIN * 2.0) / CELL.x) as usize).max(1);
        let mut filters: Vec<Option<System>> = vec![None];
        filters.extend(
            System::ALL
                .into_iter()
                .filter(|&s| self.count(s) > 0)
                .map(Some),
        );
        let count = self.library_view.games.len();

        let mut run_header = None;
        let mut set_filter = None;
        let mut open = None;
        for nav in navs {
            let active = filters
                .iter()
                .position(|f| *f == self.library_view.system_filter)
                .unwrap_or(0);
            let focus = self.library_view.focus;
            self.library_view.focus = match (focus, nav) {
                (_, Nav::Back) => {
                    self.show_library = false;
                    return;
                }
                (_, Nav::PrevTab) => {
                    set_filter = Some((active + filters.len() - 1) % filters.len());
                    focus
                }
                (_, Nav::NextTab) => {
                    set_filter = Some((active + 1) % filters.len());
                    focus
                }
                (LibraryFocus::Header(i), Nav::Left) => LibraryFocus::Header(i.saturating_sub(1)),
                (LibraryFocus::Header(i), Nav::Right) => {
                    LibraryFocus::Header((i + 1).min(HEADER_BUTTONS - 1))
                }
                (LibraryFocus::Header(_), Nav::Down) => LibraryFocus::Filters(active),
                (LibraryFocus::Header(i), Nav::Confirm) => {
                    run_header = Some(i);
                    focus
                }
                (LibraryFocus::Filters(i), Nav::Left) => LibraryFocus::Filters(i.saturating_sub(1)),
                (LibraryFocus::Filters(i), Nav::Right) => {
                    LibraryFocus::Filters((i + 1).min(filters.len() - 1))
                }
                (LibraryFocus::Filters(_), Nav::Up) => LibraryFocus::Header(0),
                (LibraryFocus::Filters(_), Nav::Down) if count > 0 => LibraryFocus::List(0),
                (LibraryFocus::Filters(i), Nav::Confirm) => {
                    set_filter = Some(i.min(filters.len() - 1));
                    focus
                }
                (LibraryFocus::List(i), Nav::Left) => LibraryFocus::List(i.saturating_sub(1)),
                (LibraryFocus::List(i), Nav::Right) => LibraryFocus::List(i + 1),
                (LibraryFocus::List(i), Nav::Up) if i < columns => LibraryFocus::Filters(active),
                (LibraryFocus::List(i), Nav::Up) => LibraryFocus::List(i - columns),
                (LibraryFocus::List(i), Nav::Down) => LibraryFocus::List(i + columns),
                (LibraryFocus::List(i), Nav::Confirm) => {
                    open = Some(i);
                    focus
                }
                _ => focus,
            };
        }
        self.library_view.focus = match self.library_view.focus {
            LibraryFocus::List(_) if count == 0 => LibraryFocus::Filters(0),
            LibraryFocus::List(i) => LibraryFocus::List(i.min(count - 1)),
            other => other,
        };
        let focus = self.library_view.focus;
        let painter = ui.painter().clone();
        self.room_backdrop(ui, super::home::Spot::Shelf);

        // Título, resumen y acciones.
        let left = area.left() + MARGIN;
        let right = area.right() - MARGIN;
        painter.text(
            Pos2::new(left, area.top() + 44.0),
            Align2::LEFT_CENTER,
            "Todos los juegos",
            theme::poster(44.0),
            theme::text(),
        );
        let summary = match self.total_games() {
            0 => "Todavía no has cargado ningún juego".to_owned(),
            1 => format!(
                "1 juego  ·  {}",
                format_bytes(self.library_view.storage_bytes)
            ),
            n => format!(
                "{n} juegos  ·  {}",
                format_bytes(self.library_view.storage_bytes)
            ),
        };
        painter.text(
            Pos2::new(left, area.top() + 74.0),
            Align2::LEFT_CENTER,
            summary,
            font(15.0),
            theme::muted(),
        );
        let mut x = right;
        for (index, (label, width)) in [
            ("+ Cargar juego", 148.0),
            ("Importar carpeta", 160.0),
            ("Volver", 92.0),
        ]
        .into_iter()
        .enumerate()
        .rev()
        {
            let rect = Rect::from_min_size(
                Pos2::new(x - width, area.top() + 28.0),
                Vec2::new(width, 40.0),
            );
            let id = egui::Id::unique(("todos-cabecera", index));
            if header_pill(
                ui,
                &painter,
                rect,
                label,
                index == 0,
                focus == LibraryFocus::Header(index),
                id,
            ) {
                run_header = Some(index);
            }
            x = rect.left() - 10.0;
        }

        // Buscador y consolas.
        let row_y = area.top() + 122.0;
        let search = Rect::from_min_size(
            Pos2::new(right - 290.0, row_y - 20.0),
            Vec2::new(290.0, 40.0),
        );
        painter.rect_filled(search, theme::CORNER, theme::surface().gamma_multiply(0.86));
        let edit = egui::TextEdit::singleline(&mut self.library_view.query)
            .id(egui::Id::unique("todos-buscar"))
            .frame(egui::Frame::NONE)
            .font(font(16.0))
            .text_color(theme::text())
            .hint_text("Buscar por nombre");
        let typed = ui.scope_builder(
            egui::UiBuilder::new().max_rect(search.shrink2(Vec2::new(14.0, 9.0))),
            |ui| ui.add_sized(ui.available_size(), edit),
        );
        let writing = typed.inner.has_focus();
        painter.rect_stroke(
            search,
            theme::CORNER,
            Stroke::new(
                if writing { 2.0 } else { 1.0 },
                if writing {
                    theme::text()
                } else {
                    Color32::from_white_alpha(90)
                },
            ),
            egui::StrokeKind::Inside,
        );
        if typed.inner.changed() {
            self.library_view.dirty = true;
        }
        let mut x = left;
        for (index, filter) in filters.iter().enumerate() {
            let label = filter.map_or("Todas", system_title);
            let on = *filter == self.library_view.system_filter;
            let focused = focus == LibraryFocus::Filters(index);
            let width = painter
                .layout_no_wrap(label.to_owned(), display(16.0), Color32::WHITE)
                .size()
                .x;
            let rect = Rect::from_min_size(Pos2::new(x, row_y - 20.0), Vec2::new(width, 40.0));
            if rect.right() > search.left() - 16.0 {
                break;
            }
            let response = ui.interact(
                rect.expand2(Vec2::new(8.0, 0.0)),
                egui::Id::unique(("todos-filtro", index)),
                Sense::click(),
            );
            if response.clicked() {
                set_filter = Some(index);
            }
            let color = if on || focused || response.hovered() {
                theme::text()
            } else {
                theme::muted()
            };
            painter.text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                label,
                display(16.0),
                color,
            );
            if on || focused {
                let line =
                    Rect::from_min_size(Pos2::new(x, rect.bottom() - 3.0), Vec2::new(width, 3.0));
                let light = filter.map_or(theme::accent(), scene::system_light);
                painter.rect_filled(line, 1, if focused { Color32::WHITE } else { light });
            }
            x += width + 28.0;
        }

        // Portadas (solo se dibujan las filas visibles).
        let grid = Rect::from_min_max(
            Pos2::new(left, area.top() + 158.0),
            Pos2::new(right + 20.0, area.bottom()),
        );
        if count == 0 {
            let text = if self.total_games() == 0 {
                "Pulsa «+ Cargar juego» y elige tu ROM, ISO o ZIP."
            } else {
                "No tienes ningún juego con ese nombre."
            };
            painter.text(
                grid.left_top() + Vec2::new(0.0, 40.0),
                Align2::LEFT_CENTER,
                text,
                font(18.0),
                theme::text(),
            );
        }
        let ctx = ui.ctx().clone();
        let moved = navs
            .iter()
            .any(|n| matches!(n, Nav::Up | Nav::Down | Nav::Left | Nav::Right));
        ui.scope_builder(egui::UiBuilder::new().max_rect(grid), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, CELL.y, count.div_ceil(columns), |ui, rows| {
                    for row in rows {
                        let (row_rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), CELL.y),
                            Sense::hover(),
                        );
                        for index in row * columns..((row + 1) * columns).min(count) {
                            let game = self.library_view.games[index].clone();
                            let cell = Rect::from_min_size(
                                row_rect.min + Vec2::new((index % columns) as f32 * CELL.x, 0.0),
                                CELL,
                            );
                            let response = ui.interact(
                                cell.shrink(6.0),
                                egui::Id::unique(("todos", game.id)),
                                Sense::click(),
                            );
                            let title = self.game_title(&game);
                            response.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, &title)
                            });
                            let focused = focus == LibraryFocus::List(index);
                            if focused && moved {
                                ui.scroll_to_rect(cell, None);
                            }
                            if response.clicked() {
                                open = Some(index);
                            }
                            let t = ctx.animate_bool_with_time(
                                response.id,
                                focused || response.hovered(),
                                0.16,
                            );
                            let system = System::from_id(&game.system).unwrap_or(System::Arcade);
                            let light = scene::system_light(system);
                            let texture = self
                                .thumbnails
                                .get(&ctx, &game)
                                .map(|t| (t.id(), t.resolution_vec2()));
                            let aspect = texture.map_or(0.75, |(_, size)| {
                                (size.x / size.y.max(1.0)).clamp(0.55, 1.5)
                            });
                            let size = Vec2::new(COVER.x, COVER.x / aspect);
                            let size = size * (COVER.y / size.y).min(1.0);
                            let bottom = Pos2::new(
                                cell.left() + COVER.x / 2.0 + 6.0,
                                cell.top() + 10.0 + COVER.y - 4.0 * t,
                            );
                            let rect = Rect::from_min_size(
                                Pos2::new(bottom.x - size.x / 2.0, bottom.y - size.y),
                                size,
                            );
                            let painter = ui.painter();
                            let face = match texture {
                                Some((id, _)) => Face::Cover(id),
                                None => Face::Title(&title, theme::palette(system)),
                            };
                            if focused {
                                theme::selection_glow(painter, rect, 6.0, t, 0.0);
                                theme::selection_ring(painter, rect.expand(2.0), 0.0, t, 0.0);
                            }
                            scene::row_box(painter, rect, face, light, 0.35 + 0.65 * t);
                            let color =
                                theme::lerp_color(theme::muted(), theme::text(), 0.55 + 0.45 * t);
                            let name =
                                theme::elide(painter, &title, &display(15.0), COVER.x + 14.0);
                            let line = Pos2::new(cell.left() + 6.0, cell.top() + COVER.y + 30.0);
                            painter.text(line, Align2::LEFT_CENTER, name, display(15.0), color);
                            painter.text(
                                line + Vec2::new(0.0, 19.0),
                                Align2::LEFT_CENTER,
                                system_title(system),
                                font(13.0),
                                theme::muted(),
                            );
                        }
                    }
                });
        });

        if let Some(index) = set_filter {
            self.library_view.system_filter = filters[index];
            self.library_view.dirty = true;
        }
        match run_header {
            Some(0) => self.import_games_dialog(self.library_view.system_filter),
            Some(1) => self.import_folder_dialog(self.library_view.system_filter),
            Some(_) => self.show_library = false,
            None => {}
        }
        if let Some(game) = open.and_then(|i| self.library_view.games.get(i).cloned()) {
            self.show_library = false;
            self.show_game(&game);
        }
    }
}
