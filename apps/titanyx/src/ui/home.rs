//! Selector de consolas en «escenario»: fondo aurora teñido con la consola
//! elegida, la tarjeta central sobre un marco con chaflanes y un pedestal,
//! las vecinas en carrusel 3D (escala, desvanecido y profundidad), la ficha
//! de la consola a la izquierda y un botón inclinado para entrar.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use titanyx_launcher::System;

use super::theme::{self, display, font};
use crate::installs::InstallState;
use crate::nav::Nav;
use crate::{App, HomeFocus};

/// Tamaño de referencia de una tarjeta de sistema (las demás escalan).
const TILE: f32 = 196.0;
/// Tarjeta central del escenario.
const STAGE_CARD: f32 = 236.0;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shortcut {
    Update,
    Library,
    Plugins,
    Settings,
    Quit,
}

impl Shortcut {
    fn label(self) -> &'static str {
        match self {
            Shortcut::Update => "Actualizar",
            Shortcut::Library => "Biblioteca",
            Shortcut::Plugins => "Plugins",
            Shortcut::Settings => "Ajustes",
            Shortcut::Quit => "Salir",
        }
    }
}

/// Fabricante, año y tipo (datos de referencia, sin marcas gráficas).
pub fn system_facts(system: System) -> (&'static str, &'static str, &'static str) {
    match system {
        System::Arcade => ("RECREATIVAS", "1978", "Máquinas arcade"),
        System::Nes => ("NINTENDO", "1983", "Sobremesa · 8 bits"),
        System::Snes => ("NINTENDO", "1990", "Sobremesa · 16 bits"),
        System::GameBoyAdvance => ("NINTENDO", "2001", "Portátil · 32 bits"),
        System::Ps1 => ("SONY", "1994", "Sobremesa · 32 bits"),
        System::Ps2 => ("SONY", "2000", "Sobremesa · 128 bits"),
        System::GameCube => ("NINTENDO", "2001", "Sobremesa · 128 bits"),
        System::Wii => ("NINTENDO", "2006", "Sobremesa · control por movimiento"),
        System::Ps3 => ("SONY", "2006", "Sobremesa · alta definición"),
        System::Ps4 => ("SONY", "2013", "Sobremesa · x86-64"),
    }
}

impl App {
    pub fn home_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        let systems = System::ALL;
        let shortcuts = self.visible_shortcuts();
        for nav in navs {
            match (self.home.focus, nav) {
                (HomeFocus::Tiles, Nav::Left | Nav::PrevTab) => {
                    self.home.selected = self.home.selected.saturating_sub(1);
                }
                (HomeFocus::Tiles, Nav::Right | Nav::NextTab) => {
                    self.home.selected = (self.home.selected + 1).min(systems.len() - 1);
                }
                (HomeFocus::Tiles, Nav::Up) => self.home.focus = HomeFocus::Shortcut(0),
                (HomeFocus::Tiles, Nav::Confirm) => {
                    return self.open_system(systems[self.home.selected]);
                }
                (HomeFocus::Shortcut(i), Nav::Left) => {
                    self.home.focus = HomeFocus::Shortcut(i.saturating_sub(1))
                }
                (HomeFocus::Shortcut(i), Nav::Right) => {
                    self.home.focus =
                        HomeFocus::Shortcut((i + 1).min(shortcuts.len().saturating_sub(1)));
                }
                (HomeFocus::Shortcut(_), Nav::Down | Nav::Back) => {
                    self.home.focus = HomeFocus::Tiles
                }
                (HomeFocus::Shortcut(i), Nav::Confirm) => {
                    if let Some(&sc) = shortcuts.get(i) {
                        self.run_shortcut(sc);
                    }
                }
                _ => {}
            }
        }

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        let system = systems[self.home.selected];
        let palette = theme::palette(system);

        // Fondo: el tinte sigue suavemente a la consola elegida.
        let tint = animated_color(ui.ctx(), "home-tint", palette.top);
        theme::aurora(ui.painter(), area, tint, time, 1.0);

        self.status_chips(ui, area);
        self.shortcuts(ui, area, time);

        // Geometría del escenario.
        let left_column = area.left() + 64.0;
        let info_width = (area.width() * 0.30).clamp(300.0, 420.0);
        let button_w = 236.0;
        let stage_left = left_column + info_width;
        let stage_right = area.right() - button_w - 72.0;
        let stage_center = Pos2::new(
            (stage_left + stage_right) / 2.0,
            area.top() + area.height() * 0.47,
        );

        self.system_info(
            ui,
            Pos2::new(left_column, area.top() + 128.0),
            info_width - 24.0,
            system,
        );
        if let Some(open) = self.stage(
            ui,
            stage_center,
            (stage_left - 40.0, stage_right + 40.0),
            time,
        ) {
            return self.open_system(open);
        }

        // Botón de entrar, a la derecha del escenario.
        let installed = self.is_installed(system);
        let label = if installed {
            "Empezar a jugar"
        } else {
            "Instalar y entrar"
        };
        let button = Rect::from_min_size(
            Pos2::new(area.right() - button_w - 48.0, stage_center.y - 34.0),
            Vec2::new(button_w, 68.0),
        );
        let focused = self.home.focus == HomeFocus::Tiles;
        if theme::slanted_button(
            ui,
            button,
            label,
            egui::Id::unique("home-enter"),
            focused,
            true,
        )
        .clicked()
        {
            return self.open_system(system);
        }
    }

    /// Carrusel 3D: devuelve el sistema a abrir si se pulsó la tarjeta central.
    fn stage(
        &mut self,
        ui: &mut egui::Ui,
        center: Pos2,
        (min_x, max_x): (f32, f32),
        time: f64,
    ) -> Option<System> {
        let systems = System::ALL;
        let ctx = ui.ctx().clone();
        let scroll = ctx.animate_value_with_time(
            egui::Id::unique("stage-scroll"),
            self.home.selected as f32,
            0.28,
        );
        let painter = ui.painter().with_clip_rect(Rect::from_min_max(
            Pos2::new(min_x, center.y - STAGE_CARD),
            Pos2::new(max_x, center.y + STAGE_CARD),
        ));

        // Pedestal y haces de luz detrás de la tarjeta central.
        let palette = theme::palette(systems[self.home.selected]);
        let tint = animated_color(&ctx, "stage-tint", palette.top);
        let pedestal_top = center.y + STAGE_CARD / 2.0 + 26.0;
        for (dx, width) in [(-70.0f32, 46.0f32), (60.0, 34.0)] {
            let beam = vec![
                Pos2::new(center.x + dx - width, pedestal_top),
                Pos2::new(center.x + dx + width, pedestal_top),
                Pos2::new(
                    center.x + dx * 0.4 + width * 0.3,
                    center.y - STAGE_CARD * 0.9,
                ),
                Pos2::new(
                    center.x + dx * 0.4 - width * 0.3,
                    center.y - STAGE_CARD * 0.9,
                ),
            ];
            painter.add(Shape::convex_polygon(
                beam,
                tint.gamma_multiply(0.07),
                Stroke::NONE,
            ));
        }
        let pedestal = vec![
            Pos2::new(center.x - 150.0, pedestal_top),
            Pos2::new(center.x + 150.0, pedestal_top),
            Pos2::new(center.x + 205.0, pedestal_top + 34.0),
            Pos2::new(center.x - 205.0, pedestal_top + 34.0),
        ];
        painter.add(Shape::convex_polygon(
            pedestal.clone(),
            Color32::from_black_alpha(110),
            Stroke::NONE,
        ));
        painter.add(Shape::closed_line(
            pedestal,
            Stroke::new(1.0, tint.gamma_multiply(0.6)),
        ));
        let engine = engine_name(systems[self.home.selected]);
        painter.text(
            Pos2::new(center.x, pedestal_top + 17.0),
            Align2::CENTER_CENTER,
            engine,
            font(13.0),
            theme::muted(),
        );

        // Marco del escenario (chaflanes) con halo.
        let frame = Rect::from_center_size(center, Vec2::splat(STAGE_CARD + 44.0));
        let halo = egui::epaint::Shadow {
            offset: [0, 0],
            blur: 40,
            spread: 4,
            color: tint.gamma_multiply(0.35),
        };
        painter.add(halo.as_shape(frame, 24));
        theme::chamfer_frame(
            &painter,
            frame,
            26.0,
            Color32::from_black_alpha(70),
            Stroke::new(1.5, tint.gamma_multiply(0.9)),
        );
        theme::chamfer_frame(
            &painter,
            frame.expand(8.0),
            30.0,
            Color32::TRANSPARENT,
            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.12)),
        );

        // Tarjetas: de la más lejana a la central, para que la central quede encima.
        let mut order: Vec<usize> = (0..systems.len()).collect();
        order.sort_by(|a, b| {
            let da = (*a as f32 - scroll).abs();
            let db = (*b as f32 - scroll).abs();
            db.total_cmp(&da)
        });
        let mut open = None;
        for index in order {
            let d = index as f32 - scroll;
            let distance = d.abs();
            // Más allá de la vecina inmediata, la tarjeta se desvanece del todo.
            let opacity =
                (1.0 - 0.15 * distance.min(1.0) - 1.8 * (distance - 1.0).max(0.0)).clamp(0.0, 1.0);
            if opacity <= 0.01 {
                continue;
            }
            let near = distance.min(1.0);
            let far = (distance - 1.0).max(0.0);
            let x = center.x + d.signum() * (near * 196.0 + far * 90.0);
            let scale = (1.0 - 0.30 * near - 0.12 * far).max(0.35);
            let size = STAGE_CARD * scale;
            let rect =
                Rect::from_center_size(Pos2::new(x, center.y + near * 16.0), Vec2::splat(size));

            let mut card_painter = painter.clone();
            card_painter.set_opacity(opacity);
            theme::soft_shadow(&card_painter, rect, 26, 0.8);
            let response = ui.interact(
                rect,
                egui::Id::unique(("stage-card", index)),
                Sense::click(),
            );
            let hover = ctx.animate_bool_with_time(response.id, response.hovered(), 0.12);
            self.paint_system_tile(&card_painter, rect, systems[index], hover);
            // Las vecinas quedan en penumbra.
            let shade = (near * 0.45 + far * 0.15).min(0.7);
            if shade > 0.01 {
                card_painter.rect_filled(
                    rect,
                    (30.0 * scale) as u8,
                    Color32::from_black_alpha((255.0 * shade) as u8),
                );
            }
            if index == self.home.selected && self.home.focus == HomeFocus::Tiles {
                theme::selection_ring(&card_painter, rect, 30.0 * scale, 1.0 - near, time);
            }
            if response.clicked() {
                if index == self.home.selected {
                    open = Some(systems[index]);
                } else {
                    self.home.selected = index;
                }
                self.home.focus = HomeFocus::Tiles;
            }
        }

        // Posición en la lista.
        let dots_y = pedestal_top + 56.0;
        let count = systems.len() as f32;
        for i in 0..systems.len() {
            let x = center.x + (i as f32 - (count - 1.0) / 2.0) * 16.0;
            let active = i == self.home.selected;
            let radius = if active { 4.5 } else { 3.0 };
            ui.painter().circle_filled(
                Pos2::new(x, dots_y),
                radius,
                if active {
                    theme::text()
                } else {
                    theme::muted().gamma_multiply(0.6)
                },
            );
        }
        open
    }

    /// Ficha a la izquierda: fabricante y año, nombre grande, tipo y estado.
    fn system_info(&self, ui: &mut egui::Ui, origin: Pos2, width: f32, system: System) {
        let painter = ui.painter();
        let (maker, year, kind) = system_facts(system);
        painter.text(
            origin,
            Align2::LEFT_TOP,
            format!("{maker}  ·  {year}"),
            display(15.0),
            theme::accent(),
        );

        // Nombre en grande; se reduce si no cabe en la columna.
        let title = system_title(system);
        let mut size = 60.0;
        while size > 30.0
            && painter
                .layout_no_wrap(title.to_owned(), display(size), theme::text())
                .size()
                .x
                > width
        {
            size -= 2.0;
        }
        painter.text(
            origin + Vec2::new(-2.0, 26.0),
            Align2::LEFT_TOP,
            title,
            display(size),
            theme::text(),
        );
        painter.text(
            origin + Vec2::new(0.0, 104.0),
            Align2::LEFT_TOP,
            kind,
            font(16.0),
            theme::muted(),
        );

        // Cifras: juegos y motor.
        let stats_y = origin.y + 150.0;
        let games = self.count(system);
        painter.text(
            Pos2::new(origin.x, stats_y),
            Align2::LEFT_TOP,
            games.to_string(),
            display(40.0),
            theme::text(),
        );
        painter.text(
            Pos2::new(origin.x, stats_y + 46.0),
            Align2::LEFT_TOP,
            if games == 1 { "juego" } else { "juegos" },
            font(13.0),
            theme::muted(),
        );
        let engine_x = origin.x + 120.0;
        painter.line_segment(
            [
                Pos2::new(engine_x - 22.0, stats_y + 6.0),
                Pos2::new(engine_x - 22.0, stats_y + 60.0),
            ],
            Stroke::new(1.0, theme::line()),
        );
        let engine = engine_short_name(system);
        let engine = theme::elide(painter, engine, &display(26.0), width - 130.0);
        painter.text(
            Pos2::new(engine_x, stats_y + 8.0),
            Align2::LEFT_TOP,
            engine,
            display(26.0),
            theme::text(),
        );
        painter.text(
            Pos2::new(engine_x, stats_y + 46.0),
            Align2::LEFT_TOP,
            "motor nativo",
            font(13.0),
            theme::muted(),
        );

        let (status, color) = self.system_status_line(system);
        let galley = painter.layout(status, font(14.0), color, width);
        painter.galley(Pos2::new(origin.x, stats_y + 86.0), galley, color);
    }

    /// Chips de estado arriba a la izquierda (mando, biblioteca).
    fn status_chips(&self, ui: &mut egui::Ui, area: Rect) {
        let painter = ui.painter();
        let y = area.top() + 40.0;
        let pads = self.gamepad.connected();
        let pad_label = match pads {
            0 => "Teclado".to_owned(),
            1 => "1 mando".to_owned(),
            n => format!("{n} mandos"),
        };
        let first = theme::chip(
            painter,
            Pos2::new(area.left() + 64.0, y),
            &pad_label,
            |p, c, color| {
                // Mando: cuerpo redondeado + cruceta.
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(16.0, 10.0)),
                    5,
                    Stroke::new(1.5, color),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.0, 0.0)],
                    Stroke::new(1.5, color),
                );
                p.line_segment(
                    [c + Vec2::new(-3.0, -2.0), c + Vec2::new(-3.0, 2.0)],
                    Stroke::new(1.5, color),
                );
                p.circle_filled(c + Vec2::new(4.0, 0.0), 1.4, color);
            },
        );
        let total = self.total_games();
        theme::chip(
            painter,
            Pos2::new(first.right() + 10.0, y),
            &format!("{total} en la biblioteca"),
            |p, c, color| {
                for i in 0..3 {
                    let x = c.x - 5.0 + i as f32 * 4.0;
                    p.line_segment(
                        [Pos2::new(x, c.y - 5.0), Pos2::new(x, c.y + 5.0)],
                        Stroke::new(2.0, color),
                    );
                }
            },
        );
    }

    fn visible_shortcuts(&self) -> Vec<Shortcut> {
        let mut out = Vec::with_capacity(5);
        if matches!(
            self.updater.state(),
            crate::updater::UpdateState::Available(_)
        ) {
            out.push(Shortcut::Update);
        }
        out.extend_from_slice(&[
            Shortcut::Library,
            Shortcut::Plugins,
            Shortcut::Settings,
            Shortcut::Quit,
        ]);
        out
    }

    fn run_shortcut(&mut self, shortcut: Shortcut) {
        match shortcut {
            Shortcut::Update => {
                self.updater.start_download_and_install();
                self.status = "Descargando actualización de Titanyx…".to_owned();
            }
            Shortcut::Library => self.open_library(),
            Shortcut::Plugins => {
                self.plugins_view = Default::default();
                if !self.installed_local_plugins.is_empty() {
                    self.plugins_view.tab = crate::PluginsTab::Installed;
                }
                self.screen = crate::Screen::Plugins;
                self.plugins.refresh();
            }
            Shortcut::Settings => self.open_settings(),
            Shortcut::Quit => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn paint_system_tile(&self, painter: &egui::Painter, rect: Rect, system: System, hover: f32) {
        let palette = theme::palette(system);
        let top = theme::lerp_color(palette.top, egui::Color32::WHITE, 0.08 * hover);
        theme::gradient_rect(painter, rect, 30.0, top, palette.bottom);

        // Círculos decorativos: recortados por el borde derecho, lejos de las
        // esquinas redondeadas (el recorte es rectangular).
        let deco = painter.with_clip_rect(rect.shrink(1.0));
        let deco_center = Pos2::new(rect.right() - 10.0, rect.center().y + 6.0);
        deco.circle_filled(
            deco_center,
            rect.width() * 0.26,
            palette.ink.gamma_multiply(0.08),
        );
        deco.circle_stroke(
            deco_center,
            rect.width() * 0.35,
            Stroke::new(10.0, palette.ink.gamma_multiply(0.06)),
        );

        let scale = rect.width() / TILE;
        // El nombre corto se ajusta al ancho de la tarjeta («GameCube» es largo).
        let mut label_size = 44.0 * scale;
        let max_width = rect.width() - 40.0 * scale;
        while label_size > 12.0
            && painter
                .layout_no_wrap(system.label().to_owned(), display(label_size), palette.ink)
                .size()
                .x
                > max_width
        {
            label_size -= 1.0;
        }
        painter.text(
            rect.left_bottom() + Vec2::new(20.0, -18.0) * scale,
            Align2::LEFT_BOTTOM,
            system.label(),
            display(label_size),
            palette.ink,
        );
        let count = self.count(system);
        painter.text(
            rect.left_top() + Vec2::new(20.0, 18.0) * scale,
            Align2::LEFT_TOP,
            match count {
                0 => "Sin juegos".to_owned(),
                1 => "1 juego".to_owned(),
                n => format!("{n} juegos"),
            },
            font(14.0 * scale),
            palette.ink.gamma_multiply(0.8),
        );

        // Indicador de estado: punto verde = listo; flecha = se instalará.
        let badge = rect.right_top() + Vec2::new(-24.0, 24.0) * scale;
        let installing = matches!(
            self.installs.state(system.package()),
            Some(InstallState::Queued | InstallState::Running(_))
        );
        if self.is_installed(system) {
            painter.circle_filled(badge, 6.0 * scale, theme::accent());
        } else {
            painter.circle_filled(badge, 11.0 * scale, egui::Color32::from_black_alpha(80));
            let stroke = Stroke::new(
                1.8,
                if installing {
                    theme::accent()
                } else {
                    palette.ink
                },
            );
            painter.line_segment(
                [
                    badge + Vec2::new(0.0, -5.0) * scale,
                    badge + Vec2::new(0.0, 4.0) * scale,
                ],
                stroke,
            );
            painter.line_segment(
                [
                    badge + Vec2::new(-4.0, 1.0) * scale,
                    badge + Vec2::new(0.0, 5.0) * scale,
                ],
                stroke,
            );
            painter.line_segment(
                [
                    badge + Vec2::new(4.0, 1.0) * scale,
                    badge + Vec2::new(0.0, 5.0) * scale,
                ],
                stroke,
            );
        }
    }

    pub fn system_status_line(&self, system: System) -> (String, egui::Color32) {
        let package = system.package();
        match self.installs.state(package) {
            Some(InstallState::Queued) => (
                format!("Preparando la instalación de {}…", package.display_name()),
                theme::accent(),
            ),
            Some(InstallState::Running(progress)) => (
                install_progress_text(&package.display_name(), &progress),
                theme::accent(),
            ),
            Some(InstallState::Failed(error)) => (
                format!("No se pudo instalar {}: {error}", package.display_name()),
                theme::DANGER,
            ),
            _ if self.is_installed(system) => (
                format!("{} · listo para jugar", engine_name(system)),
                theme::muted(),
            ),
            _ => (
                format!(
                    "Al entrar se instalará {} automáticamente",
                    package.display_name()
                ),
                theme::muted(),
            ),
        }
    }

    /// Accesos directos arriba a la derecha (como los iconos de una consola).
    fn shortcuts(&mut self, ui: &mut egui::Ui, area: Rect, time: f64) {
        let painter = ui.painter().clone();
        let size = 46.0;
        let gap = 14.0;
        let shortcuts = self.visible_shortcuts();
        let total = shortcuts.len();
        for (i, shortcut) in shortcuts.into_iter().enumerate() {
            let from_right = (total - 1 - i) as f32;
            let center = Pos2::new(
                area.right() - 64.0 - from_right * (size + gap),
                area.top() + 40.0,
            );
            let rect = Rect::from_center_size(center, Vec2::splat(size));
            let response = ui.interact(rect, egui::Id::unique(("shortcut", i)), Sense::click());
            let focused = self.home.focus == HomeFocus::Shortcut(i);
            let t =
                ui.ctx()
                    .animate_bool_with_time(response.id, focused || response.hovered(), 0.15);
            if focused {
                theme::selection_glow(&painter, rect, size / 2.0, 1.0, time);
            }
            painter.circle_filled(
                center,
                size / 2.0,
                theme::lerp_color(Color32::from_black_alpha(90), theme::surface_hi(), t),
            );
            painter.circle_stroke(
                center,
                size / 2.0,
                Stroke::new(
                    if shortcut == Shortcut::Update {
                        1.4
                    } else {
                        1.0
                    },
                    if shortcut == Shortcut::Update {
                        theme::accent().gamma_multiply(0.75)
                    } else {
                        Color32::WHITE.gamma_multiply(0.12)
                    },
                ),
            );
            if focused {
                theme::selection_ring(&painter, rect, size / 2.0, 1.0, time);
            }
            let icon_col = if shortcut == Shortcut::Update {
                theme::accent()
            } else {
                theme::lerp_color(theme::muted(), theme::text(), t)
            };
            draw_shortcut_icon(&painter, shortcut, center, icon_col);
            if t > 0.05 {
                painter.text(
                    center + Vec2::new(0.0, size / 2.0 + 12.0),
                    Align2::CENTER_TOP,
                    shortcut.label(),
                    font(12.0),
                    theme::text().gamma_multiply(t),
                );
            }
            if response.clicked() {
                self.home.focus = HomeFocus::Shortcut(i);
                self.run_shortcut(shortcut);
            }
        }
    }
}

/// Color que se desliza hacia `target` (transición suave entre consolas).
fn animated_color(ctx: &egui::Context, key: &str, target: Color32) -> Color32 {
    let channel = |name: &str, value: u8| {
        ctx.animate_value_with_time(egui::Id::unique((key, name)), f32::from(value), 0.45)
            .round() as u8
    };
    Color32::from_rgb(
        channel("r", target.r()),
        channel("g", target.g()),
        channel("b", target.b()),
    )
}

fn draw_shortcut_icon(
    painter: &egui::Painter,
    shortcut: Shortcut,
    center: Pos2,
    color: egui::Color32,
) {
    let stroke = Stroke::new(2.2, color);
    match shortcut {
        Shortcut::Update => {
            // Flecha hacia abajo dentro de un círculo parcial (actualización disponible).
            painter.line_segment(
                [center + Vec2::new(0.0, -9.0), center + Vec2::new(0.0, 5.0)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-5.0, 0.0), center + Vec2::new(0.0, 5.5)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(5.0, 0.0), center + Vec2::new(0.0, 5.5)],
                stroke,
            );
            painter.line_segment(
                [center + Vec2::new(-7.0, 9.0), center + Vec2::new(7.0, 9.0)],
                stroke,
            );
        }
        Shortcut::Library => {
            // Carpeta.
            let body = Rect::from_center_size(center + Vec2::new(0.0, 2.0), Vec2::new(26.0, 18.0));
            painter.rect_stroke(body, 3, stroke, egui::StrokeKind::Middle);
            let tab =
                Rect::from_min_size(body.left_top() + Vec2::new(0.0, -5.0), Vec2::new(11.0, 5.0));
            painter.rect_stroke(tab, 2, stroke, egui::StrokeKind::Middle);
        }
        Shortcut::Plugins => {
            // Cuatro módulos; el de arriba a la derecha, girado (= «añadir piezas»).
            for (dx, dy) in [(-5.5f32, -5.5f32), (-5.5, 5.5), (5.5, 5.5)] {
                let cell = Rect::from_center_size(center + Vec2::new(dx, dy), Vec2::splat(8.0));
                painter.rect_stroke(cell, 2, stroke, egui::StrokeKind::Middle);
            }
            let c = center + Vec2::new(5.5, -5.5);
            let diamond = vec![
                c + Vec2::new(0.0, -5.5),
                c + Vec2::new(5.5, 0.0),
                c + Vec2::new(0.0, 5.5),
                c + Vec2::new(-5.5, 0.0),
            ];
            painter.add(egui::Shape::closed_line(diamond, stroke));
        }
        Shortcut::Settings => {
            // Engranaje estilizado (anillo + cuatro muescas cardinales).
            painter.circle_stroke(center, 7.5, stroke);
            painter.circle_filled(center, 2.5, color);
            for (dx, dy) in [(0.0, -11.5), (0.0, 11.5), (-11.5, 0.0), (11.5, 0.0)] {
                painter.line_segment(
                    [
                        center + Vec2::new(dx * 0.72, dy * 0.72),
                        center + Vec2::new(dx, dy),
                    ],
                    stroke,
                );
            }
        }
        Shortcut::Quit => {
            // Botón de encendido: arco abierto arriba + trazo vertical.
            let radius = 11.0;
            let points: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = (-60.0 + 300.0 * i as f32 / 24.0 - 90.0).to_radians();
                    center + Vec2::new(a.cos(), a.sin()) * radius + Vec2::new(0.0, 1.0)
                })
                .collect();
            painter.add(egui::Shape::line(points, stroke));
            painter.line_segment(
                [
                    center + Vec2::new(0.0, -13.0),
                    center + Vec2::new(0.0, -2.0),
                ],
                stroke,
            );
        }
    }
}

pub fn system_title(system: System) -> &'static str {
    match system {
        System::Arcade => "Arcade",
        System::Nes => "NES",
        System::Snes => "Super NES",
        System::GameBoyAdvance => "Game Boy Advance",
        System::Ps1 => "PlayStation",
        System::Ps2 => "PlayStation 2",
        System::GameCube => "GameCube",
        System::Wii => "Wii",
        System::Ps3 => "PlayStation 3",
        System::Ps4 => "PlayStation 4",
    }
}

pub fn engine_short_name(system: System) -> &'static str {
    match system {
        System::Arcade => "Titanyx Arcade",
        System::Nes => "Titanyx 8-bit",
        System::Snes => "Titanyx 16-bit",
        System::GameBoyAdvance => "Titanyx GBA",
        System::Ps1 => "Titanyx PS1",
        System::Ps2 => "Titanyx PS2 HD",
        System::GameCube => "Titanyx GC",
        System::Wii => "Titanyx Wii",
        System::Ps3 => "Titanyx PS3",
        System::Ps4 => "Titanyx PS4",
    }
}

pub fn engine_name(system: System) -> String {
    format!("Motor {}", engine_short_name(system))
}

pub fn install_progress_text(name: &str, progress: &titanyx_installer::Progress) -> String {
    use titanyx_installer::Progress;
    match progress {
        Progress::Resolving => format!("Buscando la última versión de {name}…"),
        Progress::Downloading {
            done,
            total: Some(total),
        } => format!(
            "Descargando {name}… {:.1} de {:.1} MB",
            *done as f64 / 1_048_576.0,
            *total as f64 / 1_048_576.0
        ),
        Progress::Downloading { done, total: None } => {
            format!("Descargando {name}… {:.1} MB", *done as f64 / 1_048_576.0)
        }
        Progress::Verifying => format!("Verificando {name}…"),
        Progress::Extracting => format!("Instalando {name}…"),
    }
}
