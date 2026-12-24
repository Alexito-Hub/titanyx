//! Barra de título propia de Titanyx (48 px, sin marco del sistema).
//!
//! - En menús: marca Titanyx, reloj centrado, acceso rápido a Ajustes y cápsula de ventana.
//! - Durante una partida (`Screen::Playing`): conserva exactamente la misma altura y
//!   estética, añadiendo «← Salir» para volver a los juegos, título/FPS, controles rápidos
//!   (Pausar, Guardar/Cargar, Ajustes) y botón de Pantalla completa («Agrandar»).

use std::f32::consts::FRAC_PI_2;

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2, ViewportCommand};
use titanyx_launcher::System;

use super::theme::{self, font};

pub const HEIGHT: f32 = 48.0;

#[derive(Debug, Clone)]
pub struct PlayingTitlebar<'a> {
    pub game_title: &'a str,
    pub system: System,
    /// Esta consola puede guardar y cargar la partida en cualquier punto.
    pub save_states: bool,
    pub paused: bool,
    pub fps: Option<f32>,
    pub settings_open: bool,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitlebarAction {
    None,
    OpenSettings,
    ExitGame,
    TogglePause,
    QuickSave,
    QuickLoad,
    ToggleSettingsDrawer,
    ToggleFullscreen,
    TriggerUpdate,
    CloseApp,
}

pub fn show(
    ui: &mut egui::Ui,
    playing: Option<PlayingTitlebar<'_>>,
    show_settings_btn: bool,
    update_pill: Option<(&str, bool)>,
) -> TitlebarAction {
    let mut action = TitlebarAction::None;

    egui::Panel::top("titlebar")
        .exact_size(HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::NONE.fill(theme::bg_top()))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            let ctx = ui.ctx().clone();
            let painter = ui.painter().clone();

            // Fondo arrastrable (se registra primero: los botones quedan por encima).
            let drag = ui.interact(
                rect,
                egui::Id::unique("titlebar-drag"),
                Sense::click_and_drag(),
            );
            let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let is_fullscreen = playing.as_ref().is_some_and(|p| p.fullscreen);
            if !is_fullscreen {
                if drag.double_clicked() {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }

            // Línea inferior (con acento del sistema si estamos jugando).
            let line_color = playing.as_ref().map_or_else(theme::line, |p| {
                theme::palette(p.system).top.gamma_multiply(0.55)
            });
            painter.line_segment(
                [
                    Pos2::new(rect.left(), rect.bottom() - 0.5),
                    Pos2::new(rect.right(), rect.bottom() - 0.5),
                ],
                Stroke::new(1.0, line_color),
            );

            // Controles de ventana a la derecha.
            let (controls_left, close_clicked) =
                window_controls(ui, rect, maximized, playing.as_ref().map(|p| p.fullscreen));
            if close_clicked {
                action = TitlebarAction::CloseApp;
            }

            if let Some(p) = playing {
                // Botón de pantalla completa junto a la cápsula de ventana (atajo: F).
                let fs_w = if p.fullscreen { 118.0 } else { 158.0 };
                let fs_rect = Rect::from_min_size(
                    Pos2::new(controls_left - 10.0 - fs_w, rect.center().y - 16.0),
                    Vec2::new(fs_w, 32.0),
                );
                let fs_label = if p.fullscreen {
                    "Ventana (F)"
                } else {
                    "Pantalla completa (F)"
                };
                if bar_pill(
                    ui,
                    &painter,
                    fs_rect,
                    fs_label,
                    p.fullscreen,
                    false,
                    egui::Id::unique("tb-fullscreen"),
                ) {
                    action = TitlebarAction::ToggleFullscreen;
                }

                // Botón «⚙ Ajustes» junto al de pantalla completa.
                let cfg_rect = Rect::from_min_size(
                    Pos2::new(fs_rect.left() - 8.0 - 92.0, rect.center().y - 16.0),
                    Vec2::new(92.0, 32.0),
                );
                if bar_pill(
                    ui,
                    &painter,
                    cfg_rect,
                    "Ajustes",
                    p.settings_open,
                    false,
                    egui::Id::unique("tb-settings-drawer"),
                ) {
                    action = TitlebarAction::ToggleSettingsDrawer;
                }

                let mut right_limit = cfg_rect.left() - 10.0;

                // Controles rápidos: Guardar y Cargar (si la consola puede) y Pausar.
                if p.save_states {
                    let load_rect = Rect::from_min_size(
                        Pos2::new(right_limit - 76.0, rect.center().y - 16.0),
                        Vec2::new(76.0, 32.0),
                    );
                    if bar_pill(
                        ui,
                        &painter,
                        load_rect,
                        "Cargar",
                        false,
                        false,
                        egui::Id::unique("tb-qload"),
                    ) {
                        action = TitlebarAction::QuickLoad;
                    }
                    let save_rect = Rect::from_min_size(
                        Pos2::new(load_rect.left() - 6.0 - 82.0, rect.center().y - 16.0),
                        Vec2::new(82.0, 32.0),
                    );
                    if bar_pill(
                        ui,
                        &painter,
                        save_rect,
                        "Guardar",
                        false,
                        false,
                        egui::Id::unique("tb-qsave"),
                    ) {
                        action = TitlebarAction::QuickSave;
                    }
                    right_limit = save_rect.left() - 6.0;
                }
                let pause_rect = Rect::from_min_size(
                    Pos2::new(right_limit - 88.0, rect.center().y - 16.0),
                    Vec2::new(88.0, 32.0),
                );
                let pause_lbl = if p.paused { "Reanudar" } else { "Pausar" };
                if bar_pill(
                    ui,
                    &painter,
                    pause_rect,
                    pause_lbl,
                    p.paused,
                    false,
                    egui::Id::unique("tb-pause"),
                ) {
                    action = TitlebarAction::TogglePause;
                }
                right_limit = pause_rect.left() - 12.0;

                // Izquierda: botón «← Salir» para volver a la lista de juegos.
                let exit_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + 14.0, rect.center().y - 16.0),
                    Vec2::new(88.0, 32.0),
                );
                if bar_pill(
                    ui,
                    &painter,
                    exit_rect,
                    "← Salir",
                    false,
                    true,
                    egui::Id::unique("tb-exit-game"),
                ) {
                    action = TitlebarAction::ExitGame;
                }

                // Insignia de consola + FPS.
                let sys_color = theme::palette(p.system).top;
                let badge_text = match p.fps {
                    Some(fps) if fps > 1.0 => format!("{} · {:.0} fps", p.system.label(), fps),
                    _ => p.system.label().to_owned(),
                };
                let badge_w = painter
                    .layout_no_wrap(badge_text.clone(), font(12.0), theme::text())
                    .size()
                    .x
                    + 20.0;
                let badge_rect = Rect::from_min_size(
                    Pos2::new(exit_rect.right() + 10.0, rect.center().y - 12.0),
                    Vec2::new(badge_w, 24.0),
                );
                painter.rect_filled(badge_rect, 12, sys_color.gamma_multiply(0.22));
                painter.rect_stroke(
                    badge_rect,
                    12,
                    Stroke::new(1.0, sys_color.gamma_multiply(0.7)),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    badge_rect.center(),
                    Align2::CENTER_CENTER,
                    badge_text,
                    font(12.0),
                    theme::text(),
                );

                // Título limpio del juego en curso.
                let title_left = badge_rect.right() + 12.0;
                let max_title_w = (right_limit - title_left).max(40.0);
                let elided = theme::elide(&painter, p.game_title, &font(15.5), max_title_w);
                painter.text(
                    Pos2::new(title_left, rect.center().y),
                    Align2::LEFT_CENTER,
                    elided,
                    font(15.5),
                    theme::text(),
                );
            } else {
                // Modo normal (Inicio / Sistema / Plugins / Ajustes).
                // Logo Monolito + nombre en la fuente de títulos.
                let mark = Pos2::new(rect.left() + 30.0, rect.center().y);
                theme::logo_mark(&painter, mark, 28.0);
                painter.text(
                    mark + Vec2::new(22.0, 1.0),
                    Align2::LEFT_CENTER,
                    "Titanyx",
                    theme::display(19.0),
                    theme::text(),
                );

                // Reloj centrado.
                let now = chrono::Local::now();
                painter.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    now.format("%H:%M").to_string(),
                    font(17.0),
                    theme::text(),
                );
                let to_next_minute = 60 - u64::from(chrono::Timelike::second(&now));
                ctx.request_repaint_after(std::time::Duration::from_secs(to_next_minute.max(1)));

                let mut right_edge = controls_left - 10.0;
                if show_settings_btn {
                    let cfg_rect = Rect::from_min_size(
                        Pos2::new(right_edge - 94.0, rect.center().y - 16.0),
                        Vec2::new(94.0, 32.0),
                    );
                    if bar_pill(
                        ui,
                        &painter,
                        cfg_rect,
                        "Ajustes",
                        false,
                        false,
                        egui::Id::unique("tb-open-settings"),
                    ) {
                        action = TitlebarAction::OpenSettings;
                    }
                    right_edge = cfg_rect.left() - 8.0;
                }
                if let Some((label, highlight)) = update_pill {
                    let w = (painter
                        .layout_no_wrap(label.to_owned(), font(12.5), theme::text())
                        .size()
                        .x
                        + 24.0)
                        .clamp(112.0, 220.0);
                    let upd_rect = Rect::from_min_size(
                        Pos2::new(right_edge - w, rect.center().y - 16.0),
                        Vec2::new(w, 32.0),
                    );
                    if bar_pill(
                        ui,
                        &painter,
                        upd_rect,
                        label,
                        highlight,
                        false,
                        egui::Id::unique("tb-update-app"),
                    ) {
                        action = TitlebarAction::TriggerUpdate;
                    }
                }
            }
        });

    action
}

fn bar_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    active: bool,
    danger_hover: bool,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let radius = (rect.height() / 2.0) as u8;
    if active {
        painter.rect_filled(rect, radius, theme::accent().gamma_multiply(0.24));
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.1, theme::accent()),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(13.0),
            theme::text(),
        );
    } else {
        let fill_hi = if danger_hover {
            theme::lerp_color(theme::surface_hi(), theme::DANGER, 0.35)
        } else {
            theme::surface_hi()
        };
        painter.rect_filled(
            rect,
            radius,
            theme::lerp_color(theme::surface(), fill_hi, hover),
        );
        let border = if danger_hover {
            theme::lerp_color(theme::line(), theme::DANGER, 0.65 * hover)
        } else {
            theme::lerp_color(theme::line(), theme::accent(), 0.55 * hover)
        };
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let text_col = theme::lerp_color(theme::muted(), theme::text(), 0.45 + 0.55 * hover);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(13.0),
            text_col,
        );
    }
    resp.clicked()
}

/// Dibuja la cápsula de minimizar/maximizar/cerrar; devuelve `(x_izquierdo_de_capsula, close_clicked)`.
fn window_controls(
    ui: &mut egui::Ui,
    bar: Rect,
    maximized: bool,
    playing_fullscreen: Option<bool>,
) -> (f32, bool) {
    let ctx = ui.ctx().clone();
    let size = 30.0;
    let gap = 6.0;
    let capsule = Rect::from_min_size(
        Pos2::new(
            bar.right() - 14.0 - (size * 3.0 + gap * 2.0 + 12.0),
            bar.center().y - (size + 8.0) / 2.0,
        ),
        Vec2::new(size * 3.0 + gap * 2.0 + 12.0, size + 8.0),
    );
    let painter = ui.painter().clone();
    painter.rect_filled(capsule, (capsule.height() / 2.0) as u8, theme::surface());
    painter.rect_stroke(
        capsule,
        (capsule.height() / 2.0) as u8,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );

    let mut close_clicked = false;
    let mut x = capsule.left() + 6.0 + size / 2.0;
    for kind in [Control::Minimize, Control::Maximize, Control::Close] {
        let center = Pos2::new(x, capsule.center().y);
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        let response = ui.interact(
            rect,
            egui::Id::unique(("window-control", kind as u8)),
            Sense::click(),
        );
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
                painter.line_segment(
                    [center + Vec2::new(-5.0, 0.0), center + Vec2::new(5.0, 0.0)],
                    stroke,
                );
            }
            Control::Maximize if maximized || playing_fullscreen == Some(true) => {
                let back = Rect::from_center_size(center + Vec2::new(2.0, -2.0), Vec2::splat(8.0));
                let front = Rect::from_center_size(center + Vec2::new(-1.5, 1.5), Vec2::splat(8.0));
                painter.rect_stroke(back, 2, stroke, egui::StrokeKind::Middle);
                painter.rect_filled(front, 2, fill);
                painter.rect_stroke(front, 2, stroke, egui::StrokeKind::Middle);
            }
            Control::Maximize => {
                painter.rect_stroke(
                    Rect::from_center_size(center, Vec2::splat(10.0)),
                    3,
                    stroke,
                    egui::StrokeKind::Middle,
                );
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
            match kind {
                Control::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Control::Maximize => {
                    if playing_fullscreen == Some(true) {
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                    } else {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    }
                }
                Control::Close => close_clicked = true,
            }
        }
        x += size + gap;
    }

    (capsule.left(), close_clicked)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Minimize,
    Maximize,
    Close,
}
