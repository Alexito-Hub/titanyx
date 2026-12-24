//! Pantalla completa de «Ajustes» (`Screen::Settings`) y panel lateral deslizante
//! en vivo durante la partida (`settings_drawer`).
//!
//! Diseño propio de Titanyx: tarjetas oscuras con borde sutil, selectores segmentados
//! en cápsula, interruptores animados y deslizador de volumen con degradado.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use titanyx_launcher::System;
use titanyx_launcher::arcade::ArcadeEngine;

use super::theme::{self, display, font};
use crate::App;
use crate::nav::Nav;
use crate::settings::{AspectRatio, PerformanceProfile, Ps2Resolution, VideoFilter};
use crate::updater::UpdateState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Video,
    AudioSaves,
    Controls,
    System,
}

impl Default for SettingsTab {
    fn default() -> Self {
        Self::Video
    }
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::Video, Self::AudioSaves, Self::Controls, Self::System];

    fn label(self) -> &'static str {
        match self {
            Self::Video => "Rendimiento y Vídeo",
            Self::AudioSaves => "Audio y Guardado",
            Self::Controls => "Controles",
            Self::System => "Sistema",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocus {
    Tabs(usize),
    Items(usize),
}

impl Default for SettingsFocus {
    fn default() -> Self {
        Self::Tabs(0)
    }
}

#[derive(Debug, Default)]
pub struct SettingsView {
    pub tab: SettingsTab,
    pub focus: SettingsFocus,
}

impl App {
    pub fn settings_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        let mut focus_item_action: Option<isize> = None;
        let mut scrolled_focus = false;
        let mut trigger_reset = false;
        let mut clear_item = false;

        let item_count = match self.settings_view.tab {
            SettingsTab::Video => 8,
            SettingsTab::AudioSaves => 3,
            SettingsTab::Controls => self.controls_view.item_count(),
            SettingsTab::System => 4,
        };

        if let SettingsFocus::Items(i) = self.settings_view.focus
            && i >= item_count
        {
            self.settings_view.focus = SettingsFocus::Items(item_count.saturating_sub(1));
        }

        for nav in navs {
            match (self.settings_view.focus, nav) {
                (_, Nav::PrevTab) => {
                    let idx = SettingsTab::ALL
                        .iter()
                        .position(|&t| t == self.settings_view.tab)
                        .unwrap_or(0);
                    let next = idx.saturating_sub(1);
                    self.settings_view.tab = SettingsTab::ALL[next];
                    self.settings_view.focus = SettingsFocus::Tabs(next);
                    scrolled_focus = true;
                }
                (_, Nav::NextTab) => {
                    let idx = SettingsTab::ALL
                        .iter()
                        .position(|&t| t == self.settings_view.tab)
                        .unwrap_or(0);
                    let next = (idx + 1).min(SettingsTab::ALL.len() - 1);
                    self.settings_view.tab = SettingsTab::ALL[next];
                    self.settings_view.focus = SettingsFocus::Tabs(next);
                    scrolled_focus = true;
                }
                (SettingsFocus::Tabs(_), Nav::Back) => return self.go_back_from_settings(),
                (SettingsFocus::Items(_), Nav::Back) => {
                    let tab_idx = SettingsTab::ALL
                        .iter()
                        .position(|&t| t == self.settings_view.tab)
                        .unwrap_or(0);
                    self.settings_view.focus = SettingsFocus::Tabs(tab_idx);
                }
                (SettingsFocus::Tabs(i), Nav::Left) => {
                    let next = i.saturating_sub(1);
                    self.settings_view.focus = SettingsFocus::Tabs(next);
                    if let Some(&tab) = SettingsTab::ALL.get(next) {
                        self.settings_view.tab = tab;
                    }
                }
                (SettingsFocus::Tabs(i), Nav::Right) => {
                    let next = (i + 1).min(SettingsTab::ALL.len());
                    self.settings_view.focus = SettingsFocus::Tabs(next);
                    if let Some(&tab) = SettingsTab::ALL.get(next) {
                        self.settings_view.tab = tab;
                    }
                }
                (SettingsFocus::Tabs(_), Nav::Down) => {
                    self.settings_view.focus = SettingsFocus::Items(0);
                    scrolled_focus = true;
                }
                // Tras la última pestaña está el botón de restablecer.
                (SettingsFocus::Tabs(i), Nav::Confirm) if i == SettingsTab::ALL.len() => {
                    trigger_reset = true;
                }
                (SettingsFocus::Tabs(i), Nav::Confirm) => {
                    if let Some(&tab) = SettingsTab::ALL.get(i) {
                        self.settings_view.tab = tab;
                    }
                    self.settings_view.focus = SettingsFocus::Items(0);
                    scrolled_focus = true;
                }
                (SettingsFocus::Items(0), Nav::Up) => {
                    let tab_idx = SettingsTab::ALL
                        .iter()
                        .position(|&t| t == self.settings_view.tab)
                        .unwrap_or(0);
                    self.settings_view.focus = SettingsFocus::Tabs(tab_idx);
                }
                (SettingsFocus::Items(i), Nav::Up) => {
                    self.settings_view.focus = SettingsFocus::Items(i.saturating_sub(1));
                    scrolled_focus = true;
                }
                (SettingsFocus::Items(i), Nav::Down) => {
                    self.settings_view.focus = SettingsFocus::Items((i + 1).min(item_count - 1));
                    scrolled_focus = true;
                }
                (SettingsFocus::Items(_), Nav::Left) => focus_item_action = Some(-1),
                (SettingsFocus::Items(_), Nav::Right) => focus_item_action = Some(1),
                (SettingsFocus::Items(_), Nav::Confirm) => focus_item_action = Some(0),
                (SettingsFocus::Items(_), Nav::Secondary) => clear_item = true,
                _ => {}
            }
        }

        let focused_item = match self.settings_view.focus {
            SettingsFocus::Items(i) => Some(i),
            SettingsFocus::Tabs(_) => None,
        };
        let focused_tab_btn = match self.settings_view.focus {
            SettingsFocus::Tabs(i) => Some(i),
            SettingsFocus::Items(_) => None,
        };

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        theme::aurora(ui.painter(), area, theme::accent(), time, 0.55);
        let painter = ui.painter().clone();

        // Cabecera con volver.
        let back_center = Pos2::new(area.left() + 64.0, area.top() + 52.0);
        let back = ui.interact(
            Rect::from_center_size(back_center, Vec2::splat(44.0)),
            egui::Id::unique("settings-back"),
            Sense::click(),
        );
        let hover = ui
            .ctx()
            .animate_bool_with_time(back.id, back.hovered(), 0.12);
        painter.circle_filled(
            back_center,
            22.0,
            theme::lerp_color(theme::surface(), theme::surface_hi(), hover),
        );
        painter.circle_stroke(
            back_center,
            22.0,
            Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.12)),
        );
        let chevron = Stroke::new(2.4, theme::text());
        painter.line_segment(
            [
                back_center + Vec2::new(4.0, -8.0),
                back_center + Vec2::new(-4.0, 0.0),
            ],
            chevron,
        );
        painter.line_segment(
            [
                back_center + Vec2::new(-4.0, 0.0),
                back_center + Vec2::new(4.0, 8.0),
            ],
            chevron,
        );
        if back.clicked() {
            return self.go_back_from_settings();
        }
        painter.text(
            back_center + Vec2::new(40.0, -14.0),
            Align2::LEFT_CENTER,
            "MOTOR TITANYX",
            display(13.0),
            theme::accent(),
        );
        painter.text(
            back_center + Vec2::new(39.0, 10.0),
            Align2::LEFT_CENTER,
            "Ajustes",
            display(32.0),
            theme::text(),
        );

        // Pestañas superiores.
        let mut tx = area.left() + 56.0;
        let tab_y = area.top() + 104.0;
        for (idx, tab) in SettingsTab::ALL.into_iter().enumerate() {
            let label = tab.label();
            let w = (label.chars().count() as f32 * 8.4 + 34.0).max(110.0);
            let rect = Rect::from_min_size(Pos2::new(tx, tab_y), Vec2::new(w, 38.0));
            let resp = ui.interact(
                rect,
                egui::Id::unique(("settings-tab", label)),
                Sense::click(),
            );
            let active = self.settings_view.tab == tab;
            let t = ui.ctx().animate_bool_with_time(resp.id, active, 0.15);
            painter.rect_filled(
                rect,
                19,
                theme::lerp_color(theme::surface(), theme::accent(), t * 0.9),
            );
            let stroke = if focused_tab_btn == Some(idx) {
                Stroke::new(2.0, theme::accent())
            } else {
                Stroke::new(1.0, theme::lerp_color(theme::line(), theme::accent(), t))
            };
            painter.rect_stroke(rect, 19, stroke, egui::StrokeKind::Inside);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                font(14.5),
                theme::lerp_color(theme::text(), theme::bg(), t),
            );
            if resp.clicked() {
                self.settings_view.tab = tab;
                self.settings_view.focus = SettingsFocus::Tabs(idx);
            }
            tx += w + 10.0;
        }

        // Botón «Restablecer predeterminados» a la derecha de las pestañas.
        let reset_rect = Rect::from_min_size(
            Pos2::new(area.right() - 56.0 - 210.0, tab_y),
            Vec2::new(210.0, 38.0),
        );
        if quiet_pill(
            ui,
            &painter,
            reset_rect,
            "Restablecer óptimos",
            egui::Id::unique("settings-reset-btn"),
        ) || trigger_reset
        {
            let theme_keep = self.settings.active_theme.clone();
            let mut defaults = crate::settings::Settings::default();
            defaults.active_theme = theme_keep;
            self.settings.performance_profile = defaults.performance_profile;
            self.settings.aspect_ratio = defaults.aspect_ratio;
            self.settings.video_filter = defaults.video_filter;
            self.settings.vsync = defaults.vsync;
            self.settings.ps2_resolution = defaults.ps2_resolution;
            self.settings.ps2_widescreen_patches = defaults.ps2_widescreen_patches;
            self.settings.volume = defaults.volume;
            self.settings.muted = defaults.muted;
            self.settings.language_spanish = defaults.language_spanish;
            self.settings.auto_save_on_exit = defaults.auto_save_on_exit;
            self.settings.show_fps = defaults.show_fps;
            self.settings.save();
            self.status = "Ajustes restablecidos al perfil óptimo (Equilibrado HD)".to_owned();
        }
        if focused_tab_btn == Some(SettingsTab::ALL.len()) {
            painter.rect_stroke(
                reset_rect.expand(2.0),
                21,
                Stroke::new(2.0, theme::accent()),
                egui::StrokeKind::Outside,
            );
        }

        let body = Rect::from_min_max(
            Pos2::new(area.left() + 56.0, tab_y + 56.0),
            Pos2::new(area.right() - 56.0, area.bottom() - 16.0),
        );

        let mut changed = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(body.width() - 8.0);
                    match self.settings_view.tab {
                        SettingsTab::Video => {
                            changed |= self.settings_tab_video(
                                ui,
                                focused_item,
                                focus_item_action,
                                scrolled_focus,
                            )
                        }
                        SettingsTab::AudioSaves => {
                            changed |= self.settings_tab_audio_saves(
                                ui,
                                focused_item,
                                focus_item_action,
                                scrolled_focus,
                            )
                        }
                        SettingsTab::Controls => {
                            self.settings_tab_controls(
                                ui,
                                focused_item,
                                focus_item_action,
                                clear_item,
                                scrolled_focus,
                            );
                        }
                        SettingsTab::System => self.settings_tab_system(
                            ui,
                            focused_item,
                            focus_item_action,
                            scrolled_focus,
                        ),
                    }
                    ui.add_space(16.0);
                });
        });

        if changed {
            self.settings.save();
        }
    }

    fn settings_tab_video(
        &mut self,
        ui: &mut egui::Ui,
        focused_item: Option<usize>,
        nav_delta: Option<isize>,
        scrolled: bool,
    ) -> bool {
        let mut changed = false;

        // Tarjeta 1: Perfil de rendimiento + detección automática de hardware.
        settings_card(
            ui,
            "Perfil de rendimiento",
            "Equilibrado HD viene predeterminado; cámbialo o deja que Titanyx se adapte a este equipo.",
            |ui| {
                // Banda informativa del hardware detectado.
                let (hw_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 48.0), Sense::hover());
                let p = ui.painter().clone();
                p.rect_filled(hw_rect, 14, theme::bg().gamma_multiply(0.85));
                p.rect_stroke(
                    hw_rect,
                    14,
                    Stroke::new(1.0, theme::accent().gamma_multiply(0.35)),
                    egui::StrokeKind::Inside,
                );

                let btn_rect = Rect::from_min_size(
                    Pos2::new(hw_rect.right() - 196.0, hw_rect.center().y - 16.0),
                    Vec2::new(184.0, 32.0),
                );
                let auto_active = self.settings.performance_profile == PerformanceProfile::Auto;
                if accent_pill(
                    ui,
                    &p,
                    btn_rect,
                    if auto_active {
                        "Modo automático activo"
                    } else {
                        "Ajustar a este equipo"
                    },
                    !auto_active,
                    egui::Id::unique("hw-auto-btn"),
                ) || (focused_item == Some(0) && nav_delta == Some(0))
                {
                    self.settings.performance_profile = PerformanceProfile::Auto;
                    self.settings.ps2_resolution = Ps2Resolution::FollowProfile;
                    changed = true;
                }
                mark_focus(ui, hw_rect, focused_item == Some(0), scrolled, 14.0);

                let hw_text = format!(
                    "Equipo detectado: {}  ·  Sugerido: {}",
                    self.hardware.summary(),
                    self.hardware.recommended.label()
                );
                let elided = theme::elide(
                    &p,
                    &hw_text,
                    &font(13.5),
                    (btn_rect.left() - hw_rect.left() - 28.0).max(80.0),
                );
                p.text(
                    Pos2::new(hw_rect.left() + 16.0, hw_rect.center().y),
                    Align2::LEFT_CENTER,
                    elided,
                    font(13.5),
                    theme::accent(),
                );

                ui.add_space(12.0);
                let active = self.settings.performance_profile;
                if focused_item == Some(1)
                    && let Some(delta) = nav_delta
                {
                    let next = cycle_slice(
                        &PerformanceProfile::ALL,
                        active,
                        if delta == 0 { 1 } else { delta },
                    );
                    if next != active {
                        self.settings.performance_profile = next;
                        self.settings.ps2_resolution = Ps2Resolution::FollowProfile;
                        changed = true;
                    }
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "perf-profile",
                    &PerformanceProfile::ALL,
                    active,
                    PerformanceProfile::label,
                );
                mark_focus(ui, rect, focused_item == Some(1), scrolled, 20.0);
                if let Some(next) = picked {
                    self.settings.performance_profile = next;
                    self.settings.ps2_resolution = Ps2Resolution::FollowProfile;
                    changed = true;
                }
                ui.add_space(6.0);
                let resolved = self.settings.resolved_profile(&self.hardware);
                let desc = if self.settings.performance_profile == PerformanceProfile::Auto {
                    format!(
                        "{} (usando {} en este equipo)",
                        active.summary(),
                        resolved.label()
                    )
                } else {
                    active.summary().to_owned()
                };
                ui.label(
                    egui::RichText::new(desc)
                        .font(font(13.0))
                        .color(theme::muted()),
                );
            },
        );

        ui.add_space(14.0);

        // Tarjeta 2: Imagen y pantalla (para todos los sistemas).
        settings_card(
            ui,
            "Imagen y pantalla",
            "Se aplica al instante en los juegos integrados de Titanyx.",
            |ui| {
                setting_label(ui, "Relación de aspecto");
                if focused_item == Some(2)
                    && let Some(delta) = nav_delta
                {
                    let next = cycle_slice(
                        &AspectRatio::ALL,
                        self.settings.aspect_ratio,
                        if delta == 0 { 1 } else { delta },
                    );
                    if next != self.settings.aspect_ratio {
                        self.settings.aspect_ratio = next;
                        changed = true;
                    }
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "aspect-full",
                    &AspectRatio::ALL,
                    self.settings.aspect_ratio,
                    AspectRatio::label,
                );
                mark_focus(ui, rect, focused_item == Some(2), scrolled, 20.0);
                if let Some(next) = picked {
                    self.settings.aspect_ratio = next;
                    changed = true;
                }
                ui.add_space(12.0);
                setting_label(ui, "Filtro de imagen");
                if focused_item == Some(3)
                    && let Some(delta) = nav_delta
                {
                    let next = cycle_slice(
                        &VideoFilter::ALL,
                        self.settings.video_filter,
                        if delta == 0 { 1 } else { delta },
                    );
                    if next != self.settings.video_filter {
                        self.settings.video_filter = next;
                        changed = true;
                    }
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "filter-full",
                    &VideoFilter::ALL,
                    self.settings.video_filter,
                    VideoFilter::label,
                );
                mark_focus(ui, rect, focused_item == Some(3), scrolled, 20.0);
                if let Some(next) = picked {
                    self.settings.video_filter = next;
                    changed = true;
                }
                ui.add_space(12.0);
                if focused_item == Some(4) && nav_delta.is_some() {
                    self.settings.vsync = !self.settings.vsync;
                    changed = true;
                }
                if toggle_row(
                    ui,
                    "Sincronización vertical (VSync)",
                    "Evita cortes horizontales en la imagen manteniendo fluidez constante.",
                    &mut self.settings.vsync,
                    focused_item == Some(4),
                    scrolled,
                    "toggle-vsync-full",
                ) {
                    changed = true;
                }
                ui.add_space(8.0);
                if focused_item == Some(5) && nav_delta.is_some() {
                    self.settings.show_fps = !self.settings.show_fps;
                    changed = true;
                }
                if toggle_row(
                    ui,
                    "Mostrar contador de FPS en la barra superior",
                    "Muestra el rendimiento en vivo junto al nombre del juego.",
                    &mut self.settings.show_fps,
                    focused_item == Some(5),
                    scrolled,
                    "toggle-fps-full",
                ) {
                    changed = true;
                }
            },
        );

        ui.add_space(14.0);

        // Tarjeta 3: Gráficos 3D de alta definición (nativo de Titanyx).
        settings_card(
            ui,
            "Gráficos 3D en alta definición",
            "Optimizado automáticamente para el mejor balance entre fluidez y nitidez.",
            |ui| {
                setting_label(ui, "Resolución interna 3D");
                if focused_item == Some(6)
                    && let Some(delta) = nav_delta
                {
                    let next = cycle_slice(
                        &Ps2Resolution::ALL,
                        self.settings.ps2_resolution,
                        if delta == 0 { 1 } else { delta },
                    );
                    if next != self.settings.ps2_resolution {
                        self.settings.ps2_resolution = next;
                        changed = true;
                    }
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "ps2-res-full",
                    &Ps2Resolution::ALL,
                    self.settings.ps2_resolution,
                    Ps2Resolution::label,
                );
                mark_focus(ui, rect, focused_item == Some(6), scrolled, 20.0);
                if let Some(next) = picked {
                    self.settings.ps2_resolution = next;
                    changed = true;
                }
                ui.add_space(12.0);
                if focused_item == Some(7) && nav_delta.is_some() {
                    self.settings.ps2_widescreen_patches = !self.settings.ps2_widescreen_patches;
                    changed = true;
                }
                if toggle_row(
                    ui,
                    "Parches panorámicos 16:9",
                    "Adapta a pantalla ancha, sin estirar, los juegos de PS2 que lo admiten.",
                    &mut self.settings.ps2_widescreen_patches,
                    focused_item == Some(7),
                    scrolled,
                    "toggle-ps2-wide-full",
                ) {
                    changed = true;
                }
            },
        );

        changed
    }

    fn settings_tab_audio_saves(
        &mut self,
        ui: &mut egui::Ui,
        focused_item: Option<usize>,
        nav_delta: Option<isize>,
        scrolled: bool,
    ) -> bool {
        let mut changed = false;

        settings_card(
            ui,
            "Idioma predeterminado",
            "Los juegos compatibles multi-idioma arrancarán automáticamente en este idioma.",
            |ui| {
                if focused_item == Some(0) && nav_delta.is_some() {
                    self.settings.language_spanish = !self.settings.language_spanish;
                    changed = true;
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "lang-full",
                    &[true, false],
                    self.settings.language_spanish,
                    |es| {
                        if es {
                            "Español (predeterminado)"
                        } else {
                            "Inglés"
                        }
                    },
                );
                mark_focus(ui, rect, focused_item == Some(0), scrolled, 20.0);
                if let Some(next) = picked {
                    self.settings.language_spanish = next;
                    changed = true;
                }
            },
        );

        ui.add_space(14.0);

        settings_card(
            ui,
            "Audio",
            "Control de volumen maestro para las partidas.",
            |ui| {
                if focused_item == Some(1)
                    && let Some(delta) = nav_delta
                {
                    match delta {
                        0 => {
                            self.settings.muted = !self.settings.muted;
                            changed = true;
                        }
                        d => {
                            let next = (i16::from(self.settings.volume) + (d as i16) * 5)
                                .clamp(0, 100) as u8;
                            self.settings.volume = next;
                            if next > 0 {
                                self.settings.muted = false;
                            }
                            changed = true;
                        }
                    }
                }
                if volume_slider_row(
                    ui,
                    &mut self.settings.volume,
                    &mut self.settings.muted,
                    focused_item == Some(1),
                    scrolled,
                    "vol-full",
                ) {
                    changed = true;
                }
            },
        );

        ui.add_space(14.0);

        settings_card(
            ui,
            "Progreso y partidas guardadas",
            "La RAM vuelve a 0 al cerrar cada juego; solo se guarda el progreso en disco.",
            |ui| {
                if focused_item == Some(2) && nav_delta.is_some() {
                    self.settings.auto_save_on_exit = !self.settings.auto_save_on_exit;
                    changed = true;
                }
                if toggle_row(
                    ui,
                    "Autoguardar al salir (botón «Continuar»)",
                    "Guarda tu posición exacta al cerrar una partida para retomarla al instante en todas las consolas.",
                    &mut self.settings.auto_save_on_exit,
                    focused_item == Some(2),
                    scrolled,
                    "toggle-autosave-full",
                ) {
                    changed = true;
                }
                ui.add_space(10.0);
                ui.label(
                egui::RichText::new("Las Memory Cards de PlayStation y baterías internas de consolas clásicas siempre se guardan automáticamente.")
                    .font(font(13.0))
                    .color(theme::muted()),
            );
            },
        );

        changed
    }

    fn settings_tab_system(
        &mut self,
        ui: &mut egui::Ui,
        focused_item: Option<usize>,
        nav_delta: Option<isize>,
        scrolled: bool,
    ) {
        let upd_state = self.updater.state();
        let (upd_ok, upd_status, upd_btn_label, upd_primary, is_install_action) = match &upd_state {
            UpdateState::Idle => (
                true,
                format!("Versión instalada v{}", crate::updater::CURRENT_VERSION),
                "Buscar actualizaciones",
                false,
                false,
            ),
            UpdateState::Checking => (
                true,
                "Buscando nuevas versiones en GitHub…".to_owned(),
                "Buscando…",
                false,
                false,
            ),
            UpdateState::UpToDate => (
                true,
                format!("Titanyx v{} está al día", crate::updater::CURRENT_VERSION),
                "Buscar de nuevo",
                false,
                false,
            ),
            UpdateState::Available(info) => (
                false,
                format!("Nueva versión v{} disponible", info.version),
                "Actualizar ahora",
                true,
                true,
            ),
            UpdateState::Downloading {
                version,
                done,
                total,
            } => {
                let pct = match total {
                    Some(t) if *t > 0 => format!(" {}%", (*done * 100 / *t).min(100)),
                    _ => String::new(),
                };
                (
                    true,
                    format!("Descargando Titanyx v{version}{pct}…"),
                    "Descargando…",
                    false,
                    false,
                )
            }
            UpdateState::Installing { version } => (
                true,
                format!("Aplicando Titanyx v{version}…"),
                "Reiniciando…",
                false,
                false,
            ),
            UpdateState::Failed(err) => (false, err.clone(), "Reintentar", true, false),
        };
        let mut trigger_update = focused_item == Some(0) && nav_delta == Some(0);
        settings_card(
            ui,
            "Actualizaciones de Titanyx",
            "Descarga e instala nuevas versiones desde GitHub sin perder tus juegos, partidas ni ajustes.",
            |ui| {
                let mut clicked = false;
                bios_status_row(
                    ui,
                    &format!("Titanyx v{}", crate::updater::CURRENT_VERSION),
                    upd_ok,
                    &upd_status,
                    &upd_status,
                    focused_item == Some(0),
                    scrolled,
                    Some((upd_btn_label, upd_primary, &mut clicked)),
                );
                if clicked {
                    trigger_update = true;
                }
            },
        );
        if trigger_update {
            if is_install_action {
                self.updater.start_download_and_install();
                self.status = "Descargando actualización de Titanyx…".to_owned();
            } else if !matches!(
                upd_state,
                UpdateState::Checking
                    | UpdateState::Downloading { .. }
                    | UpdateState::Installing { .. }
            ) {
                self.updater.check_now();
            }
        }

        ui.add_space(14.0);

        let ps2_ok = self.has_ps2_bios();
        let ps1_ok = [
            "scph5501.bin",
            "scph5502.bin",
            "scph1001.bin",
            "scph5500.bin",
        ]
        .iter()
        .any(|f| self.paths.system_dir.join(f).is_file());
        let neogeo_ok = self
            .paths
            .system_dir
            .join("fbneo")
            .join("neogeo.zip")
            .is_file()
            || self.paths.system_dir.join("neogeo.zip").is_file();
        let gba_ok = self.paths.system_dir.join("gba_bios.bin").is_file();
        let arcade_cores_ready = ArcadeEngine::EXPLICIT
            .iter()
            .filter(|&&e| self.arcade_core_installed(e))
            .count();
        let dats_ok = self.arcade_dats_loaded();
        let arcade_engines_ok = arcade_cores_ready == ArcadeEngine::EXPLICIT.len() && dats_ok;
        let ps3_fw_ok = self.has_ps3_firmware();
        let ps4_mods = self.ps4_sys_modules_status();
        let ps4_ok = ps4_mods.present.len() == titanyx_launcher::ps4::RECOMMENDED_SYS_MODULES.len();

        let mut load_ps2_bios = false;
        let mut install_ps3_fw = false;
        let mut install_ps3_pkg = false;
        let mut load_ps4_mods = false;
        let arcade_ok_txt = if dats_ok {
            format!("{arcade_cores_ready}/3 núcleos · DATs listos")
        } else {
            format!("{arcade_cores_ready}/3 núcleos · DATs pendientes")
        };
        let ps4_status_txt = if ps4_ok {
            format!("{} módulos .sprx listos", ps4_mods.total_sprx)
        } else if ps4_mods.total_sprx > 0 {
            format!(
                "{}/{} recomendados",
                ps4_mods.present.len(),
                titanyx_launcher::ps4::RECOMMENDED_SYS_MODULES.len()
            )
        } else {
            "Sin módulos LLE (opcional)".to_owned()
        };

        settings_card(
            ui,
            "Estado de motores, BIOS y firmware",
            "Titanyx mantiene las copias necesarias protegidas internamente.",
            |ui| {
                let mut f1 = false;
                let mut f2 = false;
                let mut f3 = false;
                bios_status_row(
                    ui,
                    "Arcade (FBNeo / MAME)",
                    arcade_engines_ok,
                    &arcade_ok_txt,
                    &arcade_ok_txt,
                    false,
                    false,
                    None,
                );
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "Arcade Neo Geo",
                    neogeo_ok,
                    "neogeo.zip listo",
                    "Se instala al cargar neogeo.zip o romset",
                    false,
                    false,
                    None,
                );
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "PlayStation 3",
                    ps3_fw_ok,
                    "Firmware oficial instalado",
                    "Falta firmware PS3UPDAT.PUP",
                    focused_item == Some(1),
                    scrolled,
                    if ps3_fw_ok {
                        Some(("+ PKG / RAP", false, &mut f1))
                    } else {
                        Some(("Instalar firmware", true, &mut f1))
                    },
                );
                if f1 || (focused_item == Some(1) && nav_delta == Some(0)) {
                    if ps3_fw_ok {
                        install_ps3_pkg = true;
                    } else {
                        install_ps3_fw = true;
                    }
                }
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "PlayStation 4",
                    ps4_ok,
                    &ps4_status_txt,
                    &ps4_status_txt,
                    focused_item == Some(2),
                    scrolled,
                    Some(("+ Módulos .sprx", !ps4_ok, &mut f2)),
                );
                if f2 || (focused_item == Some(2) && nav_delta == Some(0)) {
                    load_ps4_mods = true;
                }
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "PlayStation 2",
                    ps2_ok,
                    "Lista para jugar",
                    "Falta BIOS (cárgala aquí)",
                    focused_item == Some(3),
                    scrolled,
                    (!ps2_ok).then_some(("+ Cargar BIOS", true, &mut f3)),
                );
                if f3 || (focused_item == Some(3) && nav_delta == Some(0)) {
                    if !ps2_ok {
                        load_ps2_bios = true;
                    }
                }
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "PlayStation 1",
                    ps1_ok,
                    "BIOS oficial instalada",
                    "Usando BIOS HLE integrada",
                    false,
                    false,
                    None,
                );
                ui.add_space(6.0);
                bios_status_row(
                    ui,
                    "Game Boy Advance",
                    gba_ok,
                    "gba_bios.bin listo",
                    "Usando BIOS HLE integrada",
                    false,
                    false,
                    None,
                );
            },
        );
        if load_ps2_bios {
            self.install_ps2_bios_dialog();
        }
        if install_ps3_fw {
            self.install_ps3_firmware();
        }
        if install_ps3_pkg {
            self.install_ps3_pkg_rap_dialog();
        }
        if load_ps4_mods {
            self.install_ps4_modules_dialog();
        }
    }

    /// Panel lateral deslizante durante la partida (`Screen::Playing`):
    /// se dibuja a la derecha del lienzo del juego para cambiar vídeo y audio sin salir del juego.
    pub fn settings_drawer(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0, theme::surface());
        painter.line_segment(
            [rect.left_top(), rect.left_bottom()],
            Stroke::new(1.0, theme::line()),
        );

        let system = self.playing.as_ref().map_or(System::Ps1, |p| p.system);
        let is_arcade = system == System::Arcade;
        let is_3d = matches!(
            system,
            System::Ps2 | System::GameCube | System::Wii | System::Ps3 | System::Ps4
        );
        let needs_restart = self
            .playing
            .as_ref()
            .is_some_and(|p| p.needs_engine_restart);
        let playing_game_id = self.playing.as_ref().map(|p| p.game.id);
        let current_arcade_pref = self
            .playing
            .as_ref()
            .and_then(|p| p.game.preferred_core.as_deref())
            .map(ArcadeEngine::from_id)
            .unwrap_or(ArcadeEngine::Auto);

        let inner = rect.shrink2(Vec2::new(18.0, 16.0));
        let mut changed = false;
        let mut engine_changed = false;
        let mut arcade_pick: Option<(i64, ArcadeEngine)> = None;
        let mut close_drawer = false;
        let mut restart_game = false;
        let mut exit_game = false;

        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            // Cabecera del cajón.
            let (hdr, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
            let p = ui.painter().clone();
            p.text(
                Pos2::new(hdr.left(), hdr.center().y),
                Align2::LEFT_CENTER,
                "Ajustes rápidos",
                display(20.0),
                theme::text(),
            );
            let close_rect = Rect::from_min_size(
                Pos2::new(hdr.right() - 74.0, hdr.center().y - 14.0),
                Vec2::new(74.0, 28.0),
            );
            if quiet_pill(
                ui,
                &p,
                close_rect,
                "Cerrar",
                egui::Id::unique("drawer-close"),
            ) {
                close_drawer = true;
            }

            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Audio, aspecto y filtro se aplican al instante.
                    setting_label(ui, "Volumen");
                    if volume_slider_row(
                        ui,
                        &mut self.settings.volume,
                        &mut self.settings.muted,
                        false,
                        false,
                        "vol-drawer",
                    ) {
                        changed = true;
                    }
                    ui.add_space(12.0);

                    setting_label(ui, "Relación de aspecto");
                    if let Some(next) = segmented_grid_2(
                        ui,
                        "aspect-drawer",
                        &AspectRatio::ALL,
                        self.settings.aspect_ratio,
                        AspectRatio::label,
                    ) {
                        self.settings.aspect_ratio = next;
                        changed = true;
                    }
                    ui.add_space(12.0);

                    setting_label(ui, "Filtro de imagen");
                    if let (Some(next), _) = segmented_row(
                        ui,
                        "filter-drawer",
                        &VideoFilter::ALL,
                        self.settings.video_filter,
                        VideoFilter::label,
                    ) {
                        self.settings.video_filter = next;
                        changed = true;
                    }
                    ui.add_space(12.0);
                    if is_arcade {
                        setting_label(ui, "Motor Arcade");
                        if let Some(next) = segmented_grid_2(
                            ui,
                            "arcade-eng-drawer",
                            &ArcadeEngine::ALL,
                            current_arcade_pref,
                            ArcadeEngine::label,
                        ) && let Some(gid) = playing_game_id
                        {
                            arcade_pick = Some((gid, next));
                            engine_changed = true;
                        }
                        ui.add_space(12.0);
                    }
                    if system.has_save_states()
                        && toggle_row(
                            ui,
                            "Autoguardar al salir",
                            "Guarda la posición para «Continuar».",
                            &mut self.settings.auto_save_on_exit,
                            false,
                            false,
                            "toggle-autosave-drawer",
                        )
                    {
                        changed = true;
                    }
                    ui.add_space(8.0);
                    if toggle_row(
                        ui,
                        "Mostrar FPS",
                        "Indicador en la barra superior.",
                        &mut self.settings.show_fps,
                        false,
                        false,
                        "toggle-fps-drawer",
                    ) {
                        changed = true;
                    }

                    if is_3d {
                        setting_label(ui, "Perfil de rendimiento");
                        if let Some(next) = segmented_grid_2(
                            ui,
                            "perf-drawer",
                            &PerformanceProfile::ALL,
                            self.settings.performance_profile,
                            PerformanceProfile::short_label,
                        ) {
                            self.settings.performance_profile = next;
                            self.settings.ps2_resolution = Ps2Resolution::FollowProfile;
                            changed = true;
                            engine_changed = true;
                        }
                        ui.add_space(12.0);

                        setting_label(ui, "Resolución interna 3D");
                        if let Some(next) = segmented_grid_2(
                            ui,
                            "ps2-res-drawer",
                            &[
                                Ps2Resolution::FollowProfile,
                                Ps2Resolution::X1,
                                Ps2Resolution::X2,
                                Ps2Resolution::X4,
                            ],
                            self.settings.ps2_resolution,
                            Ps2Resolution::label,
                        ) {
                            self.settings.ps2_resolution = next;
                            changed = true;
                            engine_changed = true;
                        }
                        ui.add_space(10.0);
                        if system == System::Ps2
                            && toggle_row(
                                ui,
                                "Panorámico 16:9",
                                "Adapta la imagen a pantalla ancha.",
                                &mut self.settings.ps2_widescreen_patches,
                                false,
                                false,
                                "toggle-wide-drawer",
                            )
                        {
                            changed = true;
                            engine_changed = true;
                        }
                    }

                    if needs_restart || engine_changed {
                        ui.add_space(12.0);
                        let (btn_r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 38.0),
                            Sense::hover(),
                        );
                        let p = ui.painter().clone();
                        if accent_pill(
                            ui,
                            &p,
                            btn_r,
                            "Aplicar y reiniciar juego",
                            true,
                            egui::Id::unique("engine-apply-restart"),
                        ) {
                            restart_game = true;
                        }
                    }

                    ui.add_space(16.0);
                    let (exit_r, _) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
                    let p = ui.painter().clone();
                    if danger_pill(
                        ui,
                        &p,
                        exit_r,
                        "Salir del juego",
                        egui::Id::unique("drawer-exit-game"),
                    ) {
                        exit_game = true;
                    }
                    ui.add_space(8.0);
                });
        });

        if let Some((gid, engine)) = arcade_pick {
            self.set_game_preferred_core(gid, engine);
        }
        if changed {
            self.settings.save();
        }
        if engine_changed && let Some(p) = self.playing.as_mut() {
            p.needs_engine_restart = true;
        }
        if close_drawer && let Some(p) = self.playing.as_mut() {
            p.show_settings = false;
        }
        if restart_game {
            self.restart_active_game();
        } else if exit_game {
            self.exit_active_game();
        }
    }
}

pub(super) fn settings_card(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    body: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::NONE
        .fill(theme::surface())
        .corner_radius(20)
        .inner_margin(22)
        .stroke(Stroke::new(1.0, theme::line()))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(title)
                    .font(display(20.0))
                    .color(theme::text()),
            );
            ui.add_space(2.0);
            ui.label(
                egui::RichText::new(subtitle)
                    .font(font(13.0))
                    .color(theme::muted()),
            );
            ui.add_space(14.0);
            body(ui);
        });
}

pub(super) fn setting_label(ui: &mut egui::Ui, label: &str) {
    ui.label(
        egui::RichText::new(label)
            .font(font(13.5))
            .color(theme::text()),
    );
    ui.add_space(6.0);
}

pub(super) fn cycle_slice<T: Copy + PartialEq>(items: &[T], current: T, delta: isize) -> T {
    if items.is_empty() {
        return current;
    }
    let idx = items.iter().position(|&x| x == current).unwrap_or(0) as isize;
    let len = items.len() as isize;
    let next = (idx + delta).rem_euclid(len) as usize;
    items[next]
}

pub(super) fn mark_focus(
    ui: &mut egui::Ui,
    rect: Rect,
    focused: bool,
    scroll_to: bool,
    radius: f32,
) {
    if !focused {
        return;
    }
    if scroll_to {
        ui.scroll_to_rect(rect.expand(14.0), Some(egui::Align::Center));
    }
    ui.painter().rect_stroke(
        rect.expand(2.0),
        radius,
        Stroke::new(2.0, theme::accent()),
        egui::StrokeKind::Outside,
    );
}

pub(super) fn segmented_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    options: &[T],
    active: T,
    label: impl Fn(T) -> &'static str,
) -> (Option<T>, Rect) {
    let mut picked = None;
    let total_w = ui.available_width();
    let (container, _) = ui.allocate_exact_size(Vec2::new(total_w, 40.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(container, 20, theme::bg());
    p.rect_stroke(
        container,
        20,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );

    let inner = container.shrink(3.0);
    let item_w = inner.width() / options.len().max(1) as f32;
    for (idx, &opt) in options.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(inner.left() + idx as f32 * item_w, inner.top()),
            Vec2::new(item_w, inner.height()),
        );
        let resp = ui.interact(r, egui::Id::unique((id_salt, idx)), Sense::click());
        let is_active = opt == active;
        let t = ui.ctx().animate_bool_with_time(resp.id, is_active, 0.14);
        let hover = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.10);
        if t > 0.01 {
            theme::gradient_rect(
                &p,
                r,
                17.0,
                theme::lerp_color(theme::surface_hi(), theme::accent(), t),
                theme::lerp_color(theme::surface_hi(), theme::accent_deep(), t),
            );
        } else if hover > 0.01 {
            p.rect_filled(r, 17, theme::surface_hi().gamma_multiply(hover));
        }
        let ink = theme::lerp_color(theme::muted(), theme::bg(), t);
        let ink = if !is_active {
            theme::lerp_color(ink, theme::text(), hover * 0.7)
        } else {
            ink
        };
        let txt = theme::elide(&p, label(opt), &font(13.5), (item_w - 14.0).max(20.0));
        p.text(r.center(), Align2::CENTER_CENTER, txt, font(13.5), ink);
        if resp.clicked() && !is_active {
            picked = Some(opt);
        }
    }
    (picked, container)
}

fn segmented_grid_2<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    options: &[T],
    active: T,
    label: impl Fn(T) -> &'static str,
) -> Option<T> {
    let mut picked = None;
    let total_w = ui.available_width();
    let gap = 6.0;
    let col_w = ((total_w - gap) / 2.0).max(60.0);
    for (row_idx, chunk) in options.chunks(2).enumerate() {
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, 34.0), Sense::hover());
        let p = ui.painter().clone();
        for (col_idx, &opt) in chunk.iter().enumerate() {
            let x = row_rect.left() + col_idx as f32 * (col_w + gap);
            let r = Rect::from_min_size(Pos2::new(x, row_rect.top()), Vec2::new(col_w, 34.0));
            let resp = ui.interact(
                r,
                egui::Id::unique((id_salt, row_idx, col_idx)),
                Sense::click(),
            );
            let is_active = opt == active;
            let hover = ui
                .ctx()
                .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            if is_active {
                p.rect_filled(r, 14, theme::accent().gamma_multiply(0.24));
                p.rect_stroke(
                    r,
                    14,
                    Stroke::new(1.2, theme::accent()),
                    egui::StrokeKind::Inside,
                );
                let txt = theme::elide(&p, label(opt), &font(12.5), col_w - 12.0);
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    font(12.5),
                    theme::text(),
                );
            } else {
                p.rect_filled(
                    r,
                    14,
                    theme::lerp_color(theme::bg(), theme::surface_hi(), hover),
                );
                p.rect_stroke(
                    r,
                    14,
                    Stroke::new(1.0, theme::line()),
                    egui::StrokeKind::Inside,
                );
                let txt = theme::elide(&p, label(opt), &font(12.5), col_w - 12.0);
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    font(12.5),
                    theme::muted(),
                );
            }
            if resp.clicked() && !is_active {
                picked = Some(opt);
            }
        }
        ui.add_space(6.0);
    }
    picked
}

fn toggle_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: &str,
    value: &mut bool,
    focused: bool,
    scrolled: bool,
    id_salt: &str,
) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.0), Sense::click());
    let p = ui.painter();
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    p.rect_filled(
        rect,
        14,
        theme::lerp_color(
            theme::bg().gamma_multiply(0.75),
            theme::surface_hi(),
            hover * 0.5,
        ),
    );
    p.rect_stroke(
        rect,
        14,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );

    let switch = Rect::from_min_size(
        Pos2::new(rect.right() - 14.0 - 46.0, rect.center().y - 13.0),
        Vec2::new(46.0, 26.0),
    );
    let on = ui
        .ctx()
        .animate_bool_with_time(egui::Id::unique(id_salt), *value, 0.14);
    p.rect_filled(
        switch,
        13,
        theme::lerp_color(theme::surface_hi(), theme::accent(), on),
    );
    let knob_x = switch.left() + 13.0 + on * (switch.width() - 26.0);
    p.circle_filled(Pos2::new(knob_x, switch.center().y), 9.5, Color32::WHITE);

    let max_w = (switch.left() - rect.left() - 28.0).max(60.0);
    let t = theme::elide(p, title, &font(14.0), max_w);
    let s = theme::elide(p, subtitle, &font(12.0), max_w);
    p.text(
        Pos2::new(rect.left() + 14.0, rect.top() + 17.0),
        Align2::LEFT_CENTER,
        t,
        font(14.0),
        theme::text(),
    );
    p.text(
        Pos2::new(rect.left() + 14.0, rect.bottom() - 15.0),
        Align2::LEFT_CENTER,
        s,
        font(12.0),
        theme::muted(),
    );
    mark_focus(ui, rect, focused, scrolled, 14.0);

    if resp.clicked() {
        *value = !*value;
        true
    } else {
        false
    }
}

fn volume_slider_row(
    ui: &mut egui::Ui,
    volume: &mut u8,
    muted: &mut bool,
    focused: bool,
    scrolled: bool,
    id_salt: &str,
) -> bool {
    let mut changed = false;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 14, theme::bg().gamma_multiply(0.8));
    p.rect_stroke(
        rect,
        14,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );

    let mute_rect = Rect::from_min_size(
        Pos2::new(rect.left() + 8.0, rect.center().y - 14.0),
        Vec2::new(76.0, 28.0),
    );
    if quiet_pill(
        ui,
        &p,
        mute_rect,
        if *muted { "Silencio" } else { "Sonido" },
        egui::Id::unique((id_salt, "mute")),
    ) {
        *muted = !*muted;
        changed = true;
    }

    let pct_text = if *muted {
        "0%".to_owned()
    } else {
        format!("{volume}%")
    };
    p.text(
        Pos2::new(rect.right() - 14.0, rect.center().y),
        Align2::RIGHT_CENTER,
        pct_text,
        font(13.5),
        theme::text(),
    );

    let track = Rect::from_min_max(
        Pos2::new(mute_rect.right() + 14.0, rect.center().y - 12.0),
        Pos2::new(rect.right() - 56.0, rect.center().y + 12.0),
    );
    let resp = ui.interact(
        track,
        egui::Id::unique((id_salt, "track")),
        Sense::click_and_drag(),
    );
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let frac = ((pos.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
        let new_vol = (frac * 100.0).round() as u8;
        if new_vol != *volume || *muted {
            *volume = new_vol;
            *muted = false;
            changed = true;
        }
    }

    let bar = Rect::from_min_size(
        Pos2::new(track.left(), rect.center().y - 4.0),
        Vec2::new(track.width(), 8.0),
    );
    let frac = if *muted {
        0.0
    } else {
        f32::from(*volume) / 100.0
    };
    p.rect_filled(bar, 4, theme::surface_hi());
    let filled = Rect::from_min_size(
        bar.min,
        Vec2::new((bar.width() * frac).max(0.0), bar.height()),
    );
    if filled.width() > 2.0 {
        theme::gradient_rect(&p, filled, 4.0, theme::accent(), theme::accent_deep());
    }
    let knob_x = bar.left() + bar.width() * frac;
    p.circle_filled(Pos2::new(knob_x, bar.center().y), 8.0, Color32::WHITE);
    p.circle_stroke(
        Pos2::new(knob_x, bar.center().y),
        8.0,
        Stroke::new(1.5, theme::accent()),
    );
    mark_focus(ui, rect, focused, scrolled, 14.0);
    changed
}

fn bios_status_row(
    ui: &mut egui::Ui,
    console: &str,
    ok: bool,
    ok_text: &str,
    missing_text: &str,
    focused: bool,
    scrolled: bool,
    action: Option<(&str, bool, &mut bool)>,
) {
    let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(row, 12, theme::bg().gamma_multiply(0.75));
    p.rect_stroke(
        row,
        12,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );

    let dot = Pos2::new(row.left() + 18.0, row.center().y);
    let col = if ok { theme::accent() } else { theme::WARN };
    p.circle_filled(dot, 5.0, col);
    p.text(
        Pos2::new(row.left() + 34.0, row.center().y),
        Align2::LEFT_CENTER,
        console,
        font(14.5),
        theme::text(),
    );

    let mut right = row.right() - 14.0;
    if let Some((btn_label, primary, trigger)) = action {
        let btn_w = (btn_label.len() as f32 * 7.2 + 24.0).max(118.0);
        let btn = Rect::from_min_size(
            Pos2::new(right - btn_w, row.center().y - 14.0),
            Vec2::new(btn_w, 28.0),
        );
        if accent_pill(
            ui,
            &p,
            btn,
            btn_label,
            primary,
            egui::Id::unique(("bios-load", console)),
        ) {
            *trigger = true;
        }
        right = btn.left() - 12.0;
    }
    p.text(
        Pos2::new(right, row.center().y),
        Align2::RIGHT_CENTER,
        if ok { ok_text } else { missing_text },
        font(13.0),
        col,
    );
    mark_focus(ui, row, focused, scrolled, 12.0);
}

pub(super) fn quiet_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let r = (rect.height() / 2.0) as u8;
    painter.rect_filled(
        rect,
        r,
        theme::lerp_color(theme::surface(), theme::surface_hi(), hover),
    );
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, theme::line()),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font(13.0),
        theme::text(),
    );
    resp.clicked()
}

fn accent_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    primary: bool,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let r = (rect.height() / 2.0) as u8;
    if primary {
        theme::gradient_rect(
            painter,
            rect,
            f32::from(r),
            theme::lerp_color(theme::accent(), Color32::WHITE, 0.12 * hover),
            theme::accent_deep(),
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(13.0),
            theme::bg(),
        );
    } else {
        painter.rect_filled(rect, r, theme::accent().gamma_multiply(0.18));
        painter.rect_stroke(
            rect,
            r,
            Stroke::new(1.0, theme::accent().gamma_multiply(0.6)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font(13.0),
            theme::accent(),
        );
    }
    resp.clicked()
}

fn danger_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    id: egui::Id,
) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let r = (rect.height() / 2.0) as u8;
    painter.rect_filled(
        rect,
        r,
        theme::lerp_color(theme::bg(), theme::DANGER, 0.25 + 0.65 * hover),
    );
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(1.0, theme::DANGER.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font(13.5),
        Color32::WHITE,
    );
    resp.clicked()
}
