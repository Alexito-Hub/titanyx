//! Pantalla integrada de juego (`Screen::Playing`):
//! - Los sistemas libretro (Arcade, NES, SNES, GBA, PS1) se pintan directamente en
//!   un lienzo GPU dentro de la ventana de Titanyx desde memoria compartida (60 fps,
//!   cero ventanas externas, overlays y ajustes nativos encima).
//! - Los motores GPU externos (PS2, GameCube, Wii, PS3, PS4) se incrustan sin bordes
//!   exactamente en el área del lienzo bajo la barra superior de Titanyx, encogiéndose
//!   de lado si el usuario abre el panel de Ajustes.

use std::time::Instant;

use titanyx_ipc::ToRunner;
use titanyx_launcher::System;
use titanyx_library::GameEntry;
use eframe::egui::{self, Align2, Color32, Key, Pos2, Rect, Sense, Stroke, TextureOptions, Vec2};

use super::theme::{self, display, font};
use crate::App;
use crate::embed::EmbeddedViewport;
use crate::settings::{AspectRatio, VideoFilter};

const DRAWER_WIDTH: f32 = 368.0;

pub struct PlayingState {
    pub game: GameEntry,
    pub system: System,
    pub display_title: String,
    pub paused: bool,
    pub show_settings: bool,
    pub fullscreen: bool,
    pub fullscreen_bar_revealed: bool,
    pub closing_since: Option<Instant>,
    pub needs_engine_restart: bool,
    pub started_at: Instant,
    pub active_core: Option<String>,
    pub runner_started: bool,
    /// Renderizado en GPU dentro de egui (para núcleos libretro en modo SHM).
    pub texture: Option<egui::TextureHandle>,
    pub texture_filter: VideoFilter,
    pub last_seq: u64,
    pub rgba_buf: Vec<u8>,
    pub frame_dims: (u32, u32),
    /// Acoplador Win32 para motores GPU externos (PS2, Dolphin, RPCS3, shadPS4).
    pub embed: Option<EmbeddedViewport>,
}

impl std::fmt::Debug for PlayingState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayingState")
            .field("system", &self.system)
            .field("title", &self.display_title)
            .field("paused", &self.paused)
            .finish_non_exhaustive()
    }
}

impl PlayingState {
    pub fn new(
        game: GameEntry,
        system: System,
        display_title: String,
        filter: VideoFilter,
        embed: Option<EmbeddedViewport>,
    ) -> Self {
        Self {
            game,
            system,
            display_title,
            paused: false,
            show_settings: false,
            fullscreen: false,
            fullscreen_bar_revealed: false,
            closing_since: None,
            needs_engine_restart: false,
            started_at: Instant::now(),
            active_core: None,
            runner_started: false,
            texture: None,
            texture_filter: filter,
            last_seq: 0,
            rgba_buf: Vec::new(),
            frame_dims: (0, 0),
            embed,
        }
    }
}

impl App {
    pub fn playing_screen(&mut self, ui: &mut egui::Ui) {
        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();

        // Atajos de teclado globales durante la partida (sin interferir con los controles del juego).
        let wants_kb = ctx.egui_wants_keyboard_input();
        let (f_key, f5, f7, f11, esc) = ctx.input(|i| {
            (
                !wants_kb && i.key_pressed(Key::F) && !i.modifiers.ctrl && !i.modifiers.alt,
                i.key_pressed(Key::F5),
                i.key_pressed(Key::F7),
                i.key_pressed(Key::F11),
                i.key_pressed(Key::Escape),
            )
        });
        let is_libretro = self.session.as_ref().is_some_and(|s| s.is_embedded_shm());
        let embed_keys = if !is_libretro && !wants_kb {
            self.playing
                .as_mut()
                .and_then(|p| p.embed.as_mut())
                .map(|e| e.poll_hotkeys())
                .unwrap_or_default()
        } else {
            Default::default()
        };

        if f_key || f11 || embed_keys.toggle_fullscreen {
            self.toggle_playing_fullscreen();
        }

        if is_libretro {
            if f5 {
                self.send_quick_save();
            }
            if f7 {
                self.send_quick_load();
            }
            if esc {
                if let Some(p) = self.playing.as_mut() {
                    if p.show_settings {
                        p.show_settings = false;
                    } else {
                        self.toggle_playing_pause();
                    }
                }
            }
        } else if esc || embed_keys.escape {
            if let Some(p) = self.playing.as_mut() {
                if p.fullscreen {
                    self.toggle_playing_fullscreen();
                } else {
                    p.show_settings = !p.show_settings;
                }
            }
        }

        // En pantalla completa, acercar el ratón al borde superior revela la barra de Titanyx.
        if let Some(p) = self.playing.as_mut()
            && p.fullscreen
        {
            let pointer_y = ctx.input(|i| i.pointer.hover_pos().map(|pt| pt.y));
            if let Some(y) = pointer_y {
                if y <= 8.0 {
                    p.fullscreen_bar_revealed = true;
                } else if y > super::titlebar::HEIGHT + 24.0 && !p.show_settings && !p.paused {
                    p.fullscreen_bar_revealed = false;
                }
            }
        }

        // Dividir el lienzo si el panel lateral de Ajustes está abierto (así ni PS2 lo tapa).
        let show_drawer = self.playing.as_ref().is_some_and(|p| p.show_settings);
        let drawer_w = if show_drawer { DRAWER_WIDTH.min(area.width() * 0.44) } else { 0.0 };
        let viewport = Rect::from_min_max(area.min, Pos2::new(area.right() - drawer_w, area.bottom()));

        // Fondo negro profundo del escenario de juego.
        let painter = ui.painter().clone();
        painter.rect_filled(viewport, 0, Color32::from_rgb(0x05, 0x07, 0x0B));

        if is_libretro {
            self.render_shm_gameplay(ui, &painter, viewport, time);
        } else {
            self.render_embedded_gpu_gameplay(ui, &painter, viewport, time);
        }

        // Panel lateral deslizante de Ajustes en vivo (a la derecha del juego).
        if show_drawer {
            let drawer_rect = Rect::from_min_max(Pos2::new(viewport.right(), area.top()), area.max);
            self.settings_drawer(ui, drawer_rect);
        }
    }

    fn render_shm_gameplay(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, viewport: Rect, time: f64) {
        let ctx = ui.ctx().clone();
        let (paused, show_settings, system, title, filter, aspect_setting, vol, muted, auto_save) = {
            let Some(p) = self.playing.as_ref() else { return };
            (
                p.paused,
                p.show_settings,
                p.system,
                p.display_title.clone(),
                self.settings.video_filter,
                self.settings.aspect_ratio,
                self.settings.volume,
                self.settings.muted,
                self.settings.auto_save_on_exit,
            )
        };

        let mut core_aspect = 4.0 / 3.0;
        if let Some(session) = &self.session
            && let Some(shm) = &session.shm
        {
            shm.set_audio(vol, muted);
            shm.set_auto_save_on_exit(auto_save);
            shm.set_paused(paused);

            // Reenviar teclado al puerto 0 solo si no hay pausa/modal encima.
            let kb = if !paused && !self.show_library && !show_settings {
                read_egui_retropad_keyboard(&ctx)
            } else {
                0
            };
            shm.set_keyboard_buttons(kb);
            core_aspect = shm.aspect_ratio();

            if let Some(p) = self.playing.as_mut() {
                let filter_changed = p.texture_filter != filter;
                let tex_opts = match filter {
                    VideoFilter::Sharp => TextureOptions::NEAREST,
                    VideoFilter::Smooth => TextureOptions::LINEAR,
                };
                if let Some((w, h)) = shm.latest_frame(&mut p.last_seq, &mut p.rgba_buf) {
                    p.frame_dims = (w, h);
                    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &p.rgba_buf);
                    if let Some(tex) = p.texture.as_mut()
                        && !filter_changed
                    {
                        tex.set(img, tex_opts);
                    } else {
                        p.texture = Some(ctx.load_texture("titanyx-live-game", img, tex_opts));
                        p.texture_filter = filter;
                    }
                } else if filter_changed
                    && p.frame_dims.0 > 0
                    && p.frame_dims.1 > 0
                    && !p.rgba_buf.is_empty()
                {
                    let img = egui::ColorImage::from_rgba_unmultiplied(
                        [p.frame_dims.0 as usize, p.frame_dims.1 as usize],
                        &p.rgba_buf,
                    );
                    p.texture = Some(ctx.load_texture("titanyx-live-game", img, tex_opts));
                    p.texture_filter = filter;
                }
            }
        }

        // Pintar el frame en el rectángulo con relación de aspecto exacta.
        if let Some(p) = self.playing.as_ref()
            && let Some(tex) = &p.texture
        {
            let target = fit_aspect_rect(viewport, aspect_setting, core_aspect);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.add(
                egui::epaint::RectShape::filled(target, 0, Color32::WHITE).with_texture(tex.id(), uv),
            );
        } else {
            paint_loading_stage(painter, viewport, system, &title, "Iniciando núcleo de Titanyx…", time);
        }

        // Superposición de Pausa estilo consola (nativa encima del juego).
        if paused {
            self.paint_pause_overlay(ui, painter, viewport, &title);
        } else {
            ctx.request_repaint();
        }
    }

    fn render_embedded_gpu_gameplay(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, viewport: Rect, time: f64) {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let hide_for_modal = self.show_library;

        let (attached, system, title, closing) = {
            let Some(p) = self.playing.as_mut() else { return };
            let attached = if let Some(embed) = p.embed.as_mut() {
                embed.sync(!hide_for_modal, viewport, ppp)
            } else {
                false
            };
            (attached, p.system, p.display_title.clone(), p.closing_since.is_some())
        };

        if closing {
            paint_loading_stage(painter, viewport, system, &title, "Guardando progreso y cerrando partida…", time);
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }

        if !attached {
            paint_loading_stage(painter, viewport, system, &title, "Preparando motor gráfico en HD…", time);
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            // Al pulsar dentro del área del juego, devolvemos el foco al motor gráfico embebido.
            let hit = ui.interact(viewport, egui::Id::unique("embedded-gpu-focus"), Sense::click());
            if hit.clicked()
                && let Some(p) = self.playing.as_ref()
                && let Some(embed) = &p.embed
            {
                embed.focus_game();
            }
            // Seguimiento fluido si el usuario mueve/redimensiona la ventana de Titanyx.
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
        }
    }

    fn paint_pause_overlay(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, viewport: Rect, title: &str) {
        painter.rect_filled(viewport, 0, Color32::from_black_alpha(168));
        let card = Rect::from_center_size(viewport.center(), Vec2::new(360.0, 356.0));
        theme::soft_shadow(painter, card, 24, 0.9);
        painter.rect_filled(card, 24, theme::surface());
        painter.rect_stroke(card, 24, Stroke::new(1.2, theme::accent().gamma_multiply(0.55)), egui::StrokeKind::Inside);

        painter.text(
            Pos2::new(card.center().x, card.top() + 36.0),
            Align2::CENTER_CENTER,
            "EN PAUSA",
            display(14.0),
            theme::accent(),
        );
        let elided = theme::elide(painter, title, &display(22.0), card.width() - 48.0);
        painter.text(
            Pos2::new(card.center().x, card.top() + 66.0),
            Align2::CENTER_CENTER,
            elided,
            display(22.0),
            theme::text(),
        );

        let buttons: [(&str, bool, bool); 5] = [
            ("Reanudar partida", true, false),
            ("Guardar progreso (F5)", false, false),
            ("Cargar progreso (F7)", false, false),
            ("Reiniciar juego", false, false),
            ("Salir a los juegos", false, true),
        ];
        let mut y = card.top() + 102.0;
        let btn_w = card.width() - 56.0;
        let mut chosen = None;
        for (idx, (label, primary, danger)) in buttons.into_iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(card.left() + 28.0, y), Vec2::new(btn_w, 40.0));
            let resp = ui.interact(r, egui::Id::unique(("pause-btn", idx)), Sense::click());
            let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            if primary {
                theme::gradient_rect(
                    painter,
                    r,
                    20.0,
                    theme::lerp_color(theme::accent(), Color32::WHITE, 0.12 * hover),
                    theme::accent_deep(),
                );
                painter.text(r.center(), Align2::CENTER_CENTER, label, font(15.0), theme::bg());
            } else {
                let hi = if danger {
                    theme::lerp_color(theme::surface_hi(), theme::DANGER, 0.35)
                } else {
                    theme::surface_hi()
                };
                painter.rect_filled(r, 20, theme::lerp_color(theme::bg(), hi, 0.4 + 0.6 * hover));
                let stroke = if danger {
                    theme::lerp_color(theme::line(), theme::DANGER, 0.7 * hover)
                } else {
                    theme::lerp_color(theme::line(), theme::accent(), 0.5 * hover)
                };
                painter.rect_stroke(r, 20, Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
                painter.text(r.center(), Align2::CENTER_CENTER, label, font(14.5), theme::text());
            }
            if resp.clicked() {
                chosen = Some(idx);
            }
            y += 48.0;
        }

        match chosen {
            Some(0) => self.toggle_playing_pause(),
            Some(1) => {
                self.send_quick_save();
                self.toggle_playing_pause();
            }
            Some(2) => {
                self.send_quick_load();
                self.toggle_playing_pause();
            }
            Some(3) => {
                if let Some(session) = &self.session {
                    session.send(&ToRunner::Reset);
                }
                self.toggle_playing_pause();
            }
            Some(4) => self.exit_active_game(),
            _ => {}
        }
    }
}

fn paint_loading_stage(
    painter: &egui::Painter,
    viewport: Rect,
    system: System,
    title: &str,
    subtitle: &str,
    time: f64,
) {
    let palette = theme::palette(system);
    theme::aurora(painter, viewport, palette.top, time, 0.7);
    let center = viewport.center();
    let card = Rect::from_center_size(center, Vec2::new(420.0, 152.0));
    theme::soft_shadow(painter, card, 22, 0.8);
    painter.rect_filled(card, 22, theme::surface());
    painter.rect_stroke(card, 22, Stroke::new(1.2, palette.top.gamma_multiply(0.65)), egui::StrokeKind::Inside);
    painter.text(
        Pos2::new(card.center().x, card.top() + 34.0),
        Align2::CENTER_CENTER,
        system.label().to_uppercase(),
        display(13.0),
        theme::accent(),
    );
    let elided = theme::elide(painter, title, &display(22.0), card.width() - 40.0);
    painter.text(Pos2::new(card.center().x, card.top() + 66.0), Align2::CENTER_CENTER, elided, display(22.0), theme::text());
    painter.text(Pos2::new(card.center().x, card.top() + 96.0), Align2::CENTER_CENTER, subtitle, font(13.5), theme::muted());
    let bar = Rect::from_min_size(Pos2::new(card.left() + 36.0, card.bottom() - 26.0), Vec2::new(card.width() - 72.0, 7.0));
    theme::progress_bar(painter, bar, None, time);
}

fn fit_aspect_rect(viewport: Rect, mode: AspectRatio, core_aspect: f32) -> Rect {
    if mode == AspectRatio::Fill {
        return viewport;
    }
    let target_aspect = match mode {
        AspectRatio::Auto => core_aspect.clamp(0.75, 2.4),
        AspectRatio::Classic4x3 => 4.0 / 3.0,
        AspectRatio::Widescreen16x9 => 16.0 / 9.0,
        AspectRatio::Fill => unreachable!(),
    };
    let vw = viewport.width().max(1.0);
    let vh = viewport.height().max(1.0);
    let va = vw / vh;
    let (w, h) = if va > target_aspect {
        (vh * target_aspect, vh)
    } else {
        (vw, vw / target_aspect)
    };
    Rect::from_center_size(viewport.center(), Vec2::new(w, h))
}

/// Traduce teclas mantenidas en `egui` al bitmask RetroPad estándar de libretro:
/// Flechas = Cruceta, Z/X/A/S = B/A/Y/X, Q/W = L/R, Enter = Start, Backspace/Tab = Select.
fn read_egui_retropad_keyboard(ctx: &egui::Context) -> u16 {
    ctx.input(|i| {
        let mut mask = 0u16;
        let map: &[(Key, u32)] = &[
            (Key::Z, 0),          // RETRO_DEVICE_ID_JOYPAD_B
            (Key::A, 1),          // RETRO_DEVICE_ID_JOYPAD_Y
            (Key::Backspace, 2),  // RETRO_DEVICE_ID_JOYPAD_SELECT
            (Key::Tab, 2),        // RETRO_DEVICE_ID_JOYPAD_SELECT (alternativa)
            (Key::Enter, 3),      // RETRO_DEVICE_ID_JOYPAD_START
            (Key::ArrowUp, 4),    // RETRO_DEVICE_ID_JOYPAD_UP
            (Key::ArrowDown, 5),  // RETRO_DEVICE_ID_JOYPAD_DOWN
            (Key::ArrowLeft, 6),  // RETRO_DEVICE_ID_JOYPAD_LEFT
            (Key::ArrowRight, 7), // RETRO_DEVICE_ID_JOYPAD_RIGHT
            (Key::X, 8),          // RETRO_DEVICE_ID_JOYPAD_A
            (Key::S, 9),          // RETRO_DEVICE_ID_JOYPAD_X
            (Key::Q, 10),         // RETRO_DEVICE_ID_JOYPAD_L
            (Key::W, 11),         // RETRO_DEVICE_ID_JOYPAD_R
            (Key::E, 12),         // RETRO_DEVICE_ID_JOYPAD_L2
            (Key::R, 13),         // RETRO_DEVICE_ID_JOYPAD_R2
        ];
        for &(key, bit) in map {
            if i.key_down(key) {
                mask |= 1 << bit;
            }
        }
        if i.modifiers.shift {
            mask |= 1 << 2; // Shift también sirve como Select / Coin en Arcade.
        }
        mask
    })
}
