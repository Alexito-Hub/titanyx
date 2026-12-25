//! Cine: los juegos de una consola. El elegido llena la pantalla con una escena
//! hecha en vivo a partir de su portada (fondo, luces y caja en 3D); abajo, la
//! fila con todos. Sirve para cualquier juego: sin portada, la caja lleva su nombre.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use titanyx_installer::Package;
use titanyx_launcher::System;
use titanyx_launcher::arcade::{ArcadeEngine, AuditStatus};

use super::consoles::back_button;
use super::home::{install_progress_text, system_title};
use super::scene::{self, Backdrop, Face};
use super::theme::{self, display, font, poster};
use crate::App;
use crate::SystemFocus;
use crate::compat::CompatTier;
use crate::installs::InstallState;
use crate::nav::Nav;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderAction {
    Back,
    InstallPs3Fw,
    Ps3PkgRap,
    Ps4Mods,
    Ps2Bios,
    LoadGame,
    SearchPlugin,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BottomAction {
    PlayOrInstall,
    LaunchFresh,
    CycleArcadeEngine,
    StartDelete,
    ConfirmDelete,
    CancelDelete,
}

/// Alto de las cajas de la fila: normal y elegida.
const ROW: f32 = 100.0;
const ROW_SELECTED: f32 = 128.0;
const GAP: f32 = 12.0;
const MARGIN: f32 = 56.0;
/// Ancho máximo de la columna de texto (a la derecha está la caja).
const COLUMN: f32 = 560.0;

impl App {
    pub fn system_screen(&mut self, ui: &mut egui::Ui, system: System, navs: &[Nav]) {
        let show_ps2_bios = system == System::Ps2 && !self.has_ps2_bios();
        let show_ps3_fw = system == System::Ps3
            && !self.has_ps3_firmware()
            && !matches!(
                self.installs.state(Package::Ps3Firmware),
                Some(InstallState::Queued | InstallState::Running(_))
            );
        let first_local = self.installed_local_plugins.first().cloned();

        let mut header_actions = vec![HeaderAction::Back];
        if show_ps3_fw {
            header_actions.push(HeaderAction::InstallPs3Fw);
        }
        if system == System::Ps3 {
            header_actions.push(HeaderAction::Ps3PkgRap);
        } else if system == System::Ps4 {
            header_actions.push(HeaderAction::Ps4Mods);
        } else if show_ps2_bios {
            header_actions.push(HeaderAction::Ps2Bios);
        }
        header_actions.push(HeaderAction::LoadGame);
        if first_local.is_some() {
            header_actions.push(HeaderAction::SearchPlugin);
        }

        let selected_idx = self
            .system_view
            .selected
            .min(self.games.len().saturating_sub(1));
        let selected_game = self.games.get(selected_idx).cloned();
        let mut bottom_actions = Vec::new();
        if let Some(ref g) = selected_game {
            bottom_actions.push(BottomAction::PlayOrInstall);
            let installed = self.is_installed(system);
            let (has_auto_state, _) = self.cached_game_save_status(system, g);
            let confirming = self.system_view.confirm_delete == Some(g.id);
            if installed && has_auto_state && !confirming && self.session.is_none() {
                bottom_actions.push(BottomAction::LaunchFresh);
            }
            if system == System::Arcade {
                bottom_actions.push(BottomAction::CycleArcadeEngine);
            }
            if self.system_view.confirm_delete == Some(g.id) {
                bottom_actions.push(BottomAction::ConfirmDelete);
                bottom_actions.push(BottomAction::CancelDelete);
            } else {
                bottom_actions.push(BottomAction::StartDelete);
            }
        }

        match self.system_view.focus {
            SystemFocus::Header(i) if i >= header_actions.len() => {
                self.system_view.focus = SystemFocus::Header(header_actions.len() - 1);
            }
            SystemFocus::Actions(_) if bottom_actions.is_empty() => {
                self.system_view.focus = SystemFocus::Games;
            }
            SystemFocus::Actions(i) if i >= bottom_actions.len() => {
                self.system_view.focus =
                    SystemFocus::Actions(bottom_actions.len().saturating_sub(1));
            }
            _ => {}
        }

        let mut run_header: Option<HeaderAction> = None;
        let mut run_bottom: Option<BottomAction> = None;

        for nav in navs {
            let last = self.games.len().saturating_sub(1);
            match (self.system_view.focus, nav) {
                (_, Nav::Back) => {
                    if self.system_view.confirm_delete.take().is_some() {
                        self.system_view.focus = SystemFocus::Games;
                    } else if self.system_view.focus != SystemFocus::Games {
                        self.system_view.focus = SystemFocus::Games;
                    } else {
                        return self.leave_system();
                    }
                }
                (SystemFocus::Header(i), Nav::Left) => {
                    self.system_view.focus = SystemFocus::Header(i.saturating_sub(1));
                }
                (SystemFocus::Header(i), Nav::Right) => {
                    self.system_view.focus =
                        SystemFocus::Header((i + 1).min(header_actions.len() - 1));
                }
                (SystemFocus::Header(_), Nav::Down) => {
                    self.system_view.focus = SystemFocus::Games;
                }
                (SystemFocus::Header(i), Nav::Confirm) => {
                    run_header = header_actions.get(i).copied();
                }

                (SystemFocus::Games, Nav::Up) => {
                    self.system_view.focus = SystemFocus::Header(0);
                }
                (SystemFocus::Games, Nav::Down) => {
                    if !bottom_actions.is_empty() {
                        self.system_view.focus = SystemFocus::Actions(0);
                    }
                }
                (SystemFocus::Games, Nav::Left) => {
                    if self.games.is_empty() {
                        self.system_view.empty_selected = 0;
                    } else {
                        self.system_view.selected = self.system_view.selected.saturating_sub(1);
                        self.system_view.confirm_delete = None;
                    }
                }
                (SystemFocus::Games, Nav::Right) => {
                    if self.games.is_empty() {
                        if first_local.is_some() {
                            self.system_view.empty_selected = 1;
                        }
                    } else {
                        self.system_view.selected = (self.system_view.selected + 1).min(last);
                        self.system_view.confirm_delete = None;
                    }
                }
                (SystemFocus::Games, Nav::PrevTab) if !self.games.is_empty() => {
                    self.system_view.selected = self.system_view.selected.saturating_sub(4);
                    self.system_view.confirm_delete = None;
                }
                (SystemFocus::Games, Nav::NextTab) if !self.games.is_empty() => {
                    self.system_view.selected = (self.system_view.selected + 4).min(last);
                    self.system_view.confirm_delete = None;
                }
                (SystemFocus::Games, Nav::Secondary) => {
                    if let Some(ref game) = selected_game {
                        if self.system_view.confirm_delete == Some(game.id) {
                            self.delete_game(game);
                        } else {
                            self.system_view.confirm_delete = Some(game.id);
                        }
                    }
                }
                (SystemFocus::Games, Nav::Confirm) => {
                    if let Some(InstallState::Failed(_)) = self.installs.state(system.package()) {
                        self.installs.request(system.package());
                    } else if let Some(ref game) = selected_game {
                        self.system_view.confirm_delete = None;
                        self.launch(game);
                    } else if self.system_view.empty_selected == 1
                        && let Some(ref local) = first_local
                    {
                        self.open_local_plugin(local.manifest.id.clone(), Some(system));
                        return;
                    } else {
                        self.import_games_dialog(Some(system));
                    }
                }

                (SystemFocus::Actions(_), Nav::Up) => {
                    self.system_view.focus = SystemFocus::Games;
                }
                (SystemFocus::Actions(i), Nav::Left) => {
                    self.system_view.focus = SystemFocus::Actions(i.saturating_sub(1));
                }
                (SystemFocus::Actions(i), Nav::Right) => {
                    self.system_view.focus =
                        SystemFocus::Actions((i + 1).min(bottom_actions.len().saturating_sub(1)));
                }
                (SystemFocus::Actions(_), Nav::Secondary) => {
                    if let Some(ref game) = selected_game {
                        if self.system_view.confirm_delete == Some(game.id) {
                            self.delete_game(game);
                        } else {
                            self.system_view.confirm_delete = Some(game.id);
                        }
                    }
                }
                (SystemFocus::Actions(i), Nav::Confirm) => {
                    run_bottom = bottom_actions.get(i).copied();
                }
                _ => {}
            }
        }

        if let Some(h) = run_header {
            match h {
                HeaderAction::Back => return self.leave_system(),
                HeaderAction::InstallPs3Fw => self.install_ps3_firmware(),
                HeaderAction::Ps3PkgRap => self.install_ps3_pkg_rap_dialog(),
                HeaderAction::Ps4Mods => self.install_ps4_modules_dialog(),
                HeaderAction::Ps2Bios => self.install_ps2_bios_dialog(),
                HeaderAction::LoadGame => self.import_games_dialog(Some(system)),
                HeaderAction::SearchPlugin => {
                    if let Some(local) = first_local.clone() {
                        self.open_local_plugin(local.manifest.id, Some(system));
                        return;
                    }
                }
            }
        }

        let header_focus = match self.system_view.focus {
            SystemFocus::Header(i) => header_actions.get(i).copied(),
            _ => None,
        };
        let bottom_focus = match self.system_view.focus {
            SystemFocus::Actions(i) => bottom_actions.get(i).copied(),
            _ => None,
        };

        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        let shown = self.games.get(self.system_view.selected).cloned();
        let light = self.paint_stage(ui, system, shown.as_ref(), time);
        let painter = ui.painter().clone();

        // Cabecera: volver y nombre de la consola; acciones a la derecha.
        let back_center = Pos2::new(area.left() + MARGIN + 22.0, area.top() + 30.0);
        if back_button(ui, back_center, header_focus == Some(HeaderAction::Back)) {
            return self.leave_system();
        }
        painter.text(
            back_center + Vec2::new(38.0, 0.0),
            Align2::LEFT_CENTER,
            system_title(system),
            display(20.0),
            theme::text(),
        );

        let mut right_edge = area.right() - 56.0;
        if let Some(first_local) = first_local {
            let btn = Rect::from_min_size(
                Pos2::new(right_edge - 154.0, back_center.y - 19.0),
                Vec2::new(154.0, 38.0),
            );
            if header_pill(
                ui,
                &painter,
                btn,
                "Buscar juegos…",
                true,
                header_focus == Some(HeaderAction::SearchPlugin),
                egui::Id::unique("sys-search-plugin"),
            ) {
                self.open_local_plugin(first_local.manifest.id, Some(system));
                return;
            }
            right_edge = btn.left() - 10.0;
        }
        let load_label = if system == System::Ps4 {
            "+ Cargar carpeta"
        } else {
            "+ Cargar juego"
        };
        let load_btn = Rect::from_min_size(
            Pos2::new(right_edge - 148.0, back_center.y - 19.0),
            Vec2::new(148.0, 38.0),
        );
        if header_pill(
            ui,
            &painter,
            load_btn,
            load_label,
            false,
            header_focus == Some(HeaderAction::LoadGame),
            egui::Id::unique("sys-load-game"),
        ) {
            self.import_games_dialog(Some(system));
        }
        let mut next_right = load_btn.left() - 10.0;
        if show_ps2_bios {
            let bios_btn = Rect::from_min_size(
                Pos2::new(next_right - 136.0, back_center.y - 19.0),
                Vec2::new(136.0, 38.0),
            );
            if header_pill(
                ui,
                &painter,
                bios_btn,
                "+ Cargar BIOS",
                true,
                header_focus == Some(HeaderAction::Ps2Bios),
                egui::Id::unique("sys-load-ps2-bios"),
            ) {
                self.install_ps2_bios_dialog();
            }
        } else if system == System::Ps3 {
            let pkg_btn = Rect::from_min_size(
                Pos2::new(next_right - 124.0, back_center.y - 19.0),
                Vec2::new(124.0, 38.0),
            );
            if header_pill(
                ui,
                &painter,
                pkg_btn,
                "+ PKG / RAP",
                false,
                header_focus == Some(HeaderAction::Ps3PkgRap),
                egui::Id::unique("sys-ps3-pkg"),
            ) {
                self.install_ps3_pkg_rap_dialog();
            }
            next_right = pkg_btn.left() - 10.0;
            if show_ps3_fw {
                let fw_btn = Rect::from_min_size(
                    Pos2::new(next_right - 150.0, back_center.y - 19.0),
                    Vec2::new(150.0, 38.0),
                );
                if header_pill(
                    ui,
                    &painter,
                    fw_btn,
                    "Instalar firmware",
                    true,
                    header_focus == Some(HeaderAction::InstallPs3Fw),
                    egui::Id::unique("sys-ps3-fw"),
                ) {
                    self.install_ps3_firmware();
                }
            }
        } else if system == System::Ps4 {
            let mod_btn = Rect::from_min_size(
                Pos2::new(next_right - 144.0, back_center.y - 19.0),
                Vec2::new(144.0, 38.0),
            );
            if header_pill(
                ui,
                &painter,
                mod_btn,
                "+ Módulos PS4",
                true,
                header_focus == Some(HeaderAction::Ps4Mods),
                egui::Id::unique("sys-ps4-mods"),
            ) {
                self.install_ps4_modules_dialog();
            }
        }

        let mut y = area.top() + 70.0;
        if !self.is_installed(system) {
            y = self.install_card(
                ui,
                system.package(),
                Rect::from_min_size(Pos2::new(area.left() + MARGIN, y), Vec2::new(COLUMN, 92.0)),
                time,
            );
            y += 14.0;
        } else if system == System::Ps3
            && !self.has_ps3_firmware()
            && matches!(
                self.installs.state(Package::Ps3Firmware),
                Some(InstallState::Queued | InstallState::Running(_) | InstallState::Failed(_))
            )
        {
            y = self.install_card(
                ui,
                Package::Ps3Firmware,
                Rect::from_min_size(Pos2::new(area.left() + MARGIN, y), Vec2::new(COLUMN, 92.0)),
                time,
            );
            y += 14.0;
        } else if system == System::Arcade {
            for &pkg in system.extra_packages() {
                if matches!(self.installs.state(pkg), Some(InstallState::Running(_))) {
                    y = self.install_card(
                        ui,
                        pkg,
                        Rect::from_min_size(
                            Pos2::new(area.left() + MARGIN, y),
                            Vec2::new(COLUMN, 92.0),
                        ),
                        time,
                    );
                    y += 14.0;
                    break;
                }
            }
        }
        let vault_snap = self.vault.snapshot();
        if vault_snap.busy {
            y = vault_progress_card(
                &painter,
                Rect::from_min_size(Pos2::new(area.left() + MARGIN, y), Vec2::new(COLUMN, 68.0)),
                &vault_snap.progress_text,
                vault_snap.fraction,
                time,
            );
            y += 14.0;
        } else if (system == System::Ps2 && self.has_ps2_bios())
            || (system == System::Ps3 && self.has_ps3_firmware())
        {
            // Requisito ya instalado: ocultar tarjeta de aviso.
        } else if system == System::Ps4 && self.ps4_sys_modules_status().total_sprx > 0 {
            let text = "PS4 es experimental: carga los juegos en carpeta (CUSAxxxxx con eboot.bin y sce_sys/param.sfo).";
            y = note_card(
                &painter,
                Rect::from_min_size(Pos2::new(area.left() + MARGIN, y), Vec2::new(COLUMN, 0.0)),
                text,
            );
            y += 14.0;
        } else if let Some(note) = system.user_requirement() {
            let text = if system == System::Ps2 {
                "PS2 necesita una BIOS (p. ej. SCPH-70012.bin, .rom o .zip). Cárgalo con «+ Cargar BIOS»."
            } else {
                note
            };
            y = note_card(
                &painter,
                Rect::from_min_size(Pos2::new(area.left() + MARGIN, y), Vec2::new(COLUMN, 0.0)),
                text,
            );
            y += 14.0;
        }

        let content = Rect::from_min_max(
            Pos2::new(area.left(), y),
            Pos2::new(area.right(), area.bottom() - 8.0),
        );
        if self.games.is_empty() {
            self.empty_state(ui, content, system);
            return;
        }
        self.games_row(ui, content, system, light, bottom_focus, run_bottom);
    }

    fn install_card(&mut self, ui: &mut egui::Ui, package: Package, rect: Rect, time: f64) -> f32 {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, theme::CORNER, theme::surface());
        let name = package.display_name();
        let (title, detail, fraction, failed) = match self.installs.state(package) {
            Some(InstallState::Running(progress)) => {
                let fraction = match progress {
                    titanyx_installer::Progress::Downloading {
                        done,
                        total: Some(total),
                    } if total > 0 => Some(done as f32 / total as f32),
                    _ => None,
                };
                (
                    format!("Preparando {name}"),
                    install_progress_text(&name, &progress),
                    fraction,
                    false,
                )
            }
            Some(InstallState::Failed(error)) => (
                format!("No se pudo instalar {name}"),
                error,
                Some(0.0),
                true,
            ),
            Some(InstallState::Done(_)) => (
                format!("{name} instalado"),
                "Listo".to_owned(),
                Some(1.0),
                false,
            ),
            _ => (
                format!("Preparando {name}"),
                "En cola…".to_owned(),
                None,
                false,
            ),
        };
        let left = rect.left() + 24.0;
        painter.text(
            Pos2::new(left, rect.top() + 20.0),
            Align2::LEFT_TOP,
            title,
            font(19.0),
            theme::text(),
        );
        let detail = theme::elide(&painter, &detail, &font(14.0), rect.width() - 220.0);
        painter.text(
            Pos2::new(left, rect.top() + 48.0),
            Align2::LEFT_TOP,
            detail,
            font(14.0),
            if failed {
                theme::DANGER
            } else {
                theme::muted()
            },
        );
        if failed {
            let button = Rect::from_min_size(
                Pos2::new(rect.right() - 170.0, rect.center().y - 20.0),
                Vec2::new(146.0, 40.0),
            );
            let response = ui.interact(button, egui::Id::unique("retry"), Sense::click());
            let hover = ui
                .ctx()
                .animate_bool_with_time(response.id, response.hovered(), 0.12);
            painter.rect_filled(
                button,
                theme::CORNER,
                theme::lerp_color(theme::surface_hi(), theme::accent(), 0.3 + 0.4 * hover),
            );
            painter.text(
                button.center(),
                Align2::CENTER_CENTER,
                "Reintentar",
                font(15.0),
                theme::text(),
            );
            if response.clicked() {
                self.installs.request(package);
            }
        } else {
            let bar = Rect::from_min_size(
                Pos2::new(left, rect.bottom() - 22.0),
                Vec2::new(rect.width() - 48.0, 8.0),
            );
            theme::progress_bar(&painter, bar, fraction, time);
        }
        rect.bottom()
    }

    /// Consola sin juegos: la plataforma vacía y cómo llenarla.
    fn empty_state(&mut self, ui: &mut egui::Ui, area: Rect, system: System) {
        let painter = ui.painter().clone();
        let left = area.left() + MARGIN;
        let column = COLUMN.min(area.width() * 0.42);
        let (title, body) = if self.scanning {
            ("Actualizando biblioteca…", self.scan_status.clone())
        } else {
            (
                "Aún no tienes juegos aquí",
                "Carga uno desde tu PC. Titanyx guarda su propia copia para que no se pierda."
                    .to_owned(),
            )
        };
        let y = area.top() + ((area.height() - 330.0) * 0.45).clamp(10.0, 150.0);
        let size = scene::fitting_size(&painter, title, poster, column, 2, 64.0, 34.0);
        let title = painter.layout(title.to_owned(), poster(size), theme::text(), column);
        let body = painter.layout(body, font(17.0), theme::text().gamma_multiply(0.86), column);
        let body_y = y + title.size().y + 14.0;
        let button_y = body_y + body.size().y + 26.0;
        painter.galley(Pos2::new(left, y), title, theme::text());
        painter.galley(Pos2::new(left, body_y), body, theme::text());

        let focused = |index| {
            self.system_view.focus == SystemFocus::Games && self.system_view.empty_selected == index
        };
        let (load_focused, search_focused) = (focused(0), focused(1));
        let light = scene::system_light(system);
        let load = Rect::from_min_size(Pos2::new(left, button_y), Vec2::new(210.0, 56.0));
        let label = if system == System::Ps4 {
            "Cargar carpeta"
        } else {
            "Cargar juego"
        };
        if theme::light_button(
            ui,
            load,
            label,
            egui::Id::unique("empty-load-game"),
            light,
            load_focused,
            true,
        )
        .clicked()
        {
            self.import_games_dialog(Some(system));
        }
        if let Some(local) = self.installed_local_plugins.first().cloned() {
            let search = Rect::from_min_size(
                Pos2::new(load.right() + 16.0, button_y + 9.0),
                Vec2::new(150.0, 38.0),
            );
            if header_pill(
                ui,
                &painter,
                search,
                "Buscar juegos…",
                true,
                search_focused,
                egui::Id::unique("empty-search-plugin"),
            ) {
                self.open_local_plugin(local.manifest.id, Some(system));
            }
        }
    }

    /// Fondo de la escena: la portada difuminada en una pantalla enorme, las
    /// luces con sus colores y la caja en 3D. Devuelve la luz principal.
    fn paint_stage(
        &mut self,
        ui: &mut egui::Ui,
        system: System,
        game: Option<&titanyx_library::GameEntry>,
        time: f64,
    ) -> Color32 {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().with_clip_rect(self.window);
        let image = scene::fit(self.window);
        let area = self.window;
        let palette = theme::palette(system);
        painter.rect_filled(area, 0, Color32::from_rgb(0x03, 0x02, 0x06));

        // Entrada suave cada vez que cambia el juego.
        let key = game.map(|g| g.id);
        if self.system_view.stage.is_none_or(|(shown, _)| shown != key) {
            self.system_view.stage = Some((key, time));
        }
        let since = self.system_view.stage.map_or(0.0, |(_, since)| since);
        let t = ((time - since) / 0.38).clamp(0.0, 1.0) as f32;
        let enter = 1.0 - (1.0 - t).powi(3);
        if t < 1.0 {
            ctx.request_repaint();
        }

        let path = game.and_then(|g| g.boxart.clone());
        let art = path.as_deref().and_then(|p| self.cover_art.get(&ctx, p));
        let art = art.map(|a| {
            (
                a.cover.id(),
                a.cover.resolution_vec2(),
                a.glow.id(),
                a.glow.resolution_vec2(),
                a.lights,
            )
        });
        let [light_a, light_b] = art.map_or([scene::system_light(system); 2], |a| a.4);
        if let Some((_, _, glow, size, _)) = art {
            // Pantalla del fondo (22 × 12,5 en el render) y su reflejo.
            let screen = |u: f32, v: f32| {
                scene::STAGE_CAMERA.project(image, [-11.4 + 22.0 * u, 9.0, 12.75 - 12.5 * v])
            };
            let uv = theme::cover_uv(size, Vec2::new(22.0, 12.5));
            // Teñida con la luz: una portada blanca no deja el fondo gris.
            let tint = theme::lerp_color(Color32::WHITE, light_a, 0.62);
            let level = |k: f32| theme::lerp_color(Color32::BLACK, tint, k * enter);
            painter.add(scene::warped(Some(glow), uv, screen, |_| level(0.50)));
            let floor = |u: f32, v: f32| {
                scene::STAGE_CAMERA.project(image, [-11.4 + 22.0 * u, 9.0, 0.25 - 9.0 * v])
            };
            let flipped = Rect::from_min_max(uv.left_bottom(), uv.right_top());
            painter.add(scene::warped(Some(glow), flipped, floor, |v| {
                level(0.20 * (1.0 - v))
            }));
        }
        for (backdrop, light) in [(Backdrop::LightA, light_a), (Backdrop::LightB, light_b)] {
            if let Some(texture) = self.scenes.get(&ctx, backdrop) {
                scene::image(&painter, image, texture, scene::additive(light, 0.92));
            }
        }
        if let Some(game) = game {
            let title = self.game_title(game);
            // Mientras la portada se decodifica no se enseña una caja falsa.
            let loading = path.is_some()
                && art.is_none()
                && self.cover_art.is_pending(path.as_deref().unwrap_or(""));
            if !loading {
                let (face, aspect) = match art {
                    Some((cover, size, ..)) => (Face::Cover(cover), size.x / size.y.max(1.0)),
                    None => (Face::Title(&title, palette), 0.75),
                };
                scene::stage_box(
                    &painter,
                    image,
                    face,
                    aspect,
                    light_b,
                    0.22 * (1.0 - enter),
                    enter,
                );
            }
        }
        let dark = Color32::from_black_alpha;
        scene::text_shade(&painter, area);
        let bottom = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - 250.0), area.max);
        scene::vertical_fade(&painter, bottom, dark(0), dark(235));
        let top = Rect::from_min_size(area.min, Vec2::new(area.width(), 110.0));
        scene::vertical_fade(&painter, top, dark(170), dark(0));
        light_a
    }

    /// Título y acciones a la izquierda; la fila con todos los juegos, abajo.
    fn games_row(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        system: System,
        light: Color32,
        bottom_focus: Option<BottomAction>,
        run_bottom: Option<BottomAction>,
    ) {
        let ctx = ui.ctx().clone();
        let painter = ui.painter().clone();
        let selected = self.system_view.selected.min(self.games.len() - 1);
        let row_bottom = area.bottom() - 58.0;

        // Ancho de cada caja según su portada, y desplazamiento de la fila.
        let mut boxes = Vec::with_capacity(self.games.len());
        let mut x = 0.0;
        for index in 0..self.games.len() {
            let item = self.games[index].clone();
            let t = ctx.animate_bool_with_time(
                egui::Id::unique(("game", item.id)),
                index == selected,
                0.18,
            );
            let height = ROW + (ROW_SELECTED - ROW) * t;
            let aspect = self
                .thumbnails
                .aspect(item.id)
                .unwrap_or(0.75)
                .clamp(0.55, 1.5);
            boxes.push((x, Vec2::new(height * aspect, height), t));
            x += height * aspect + GAP;
        }
        let visible = area.width() - MARGIN * 2.0;
        let target = (boxes[selected].0 - visible * 0.4).clamp(0.0, (x - GAP - visible).max(0.0));
        let scroll = ctx.animate_value_with_time(egui::Id::unique("games-scroll"), target, 0.22);

        let game = self.games[selected].clone();
        let mut to_launch = None;
        for (index, &(offset, size, t)) in boxes.iter().enumerate() {
            let rect = Rect::from_min_size(
                Pos2::new(area.left() + MARGIN + offset - scroll, row_bottom - size.y),
                size,
            );
            if rect.left() > area.right() || rect.right() < area.left() {
                continue;
            }
            let item = self.games[index].clone();
            let title = self.game_title(&item);
            let response = ui.interact(
                rect,
                egui::Id::unique(("game-hit", item.id)),
                Sense::click(),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            if response.clicked() {
                if index == selected {
                    to_launch = Some(item.clone());
                } else {
                    self.system_view.selected = index;
                    self.system_view.confirm_delete = None;
                }
            }
            let face = match self.thumbnails.get(&ctx, &item) {
                Some(texture) => Face::Cover(texture.id()),
                None => Face::Title(&title, theme::palette(system)),
            };
            let near = t.max(if response.hovered() { 0.5 } else { 0.0 });
            scene::row_box(&painter, rect, face, light, near);
            if t > 0.05 {
                let line = Rect::from_min_size(
                    rect.left_bottom() + Vec2::new(0.0, 8.0),
                    Vec2::new(rect.width(), 3.0),
                );
                painter.rect_filled(line, 1, light.gamma_multiply(t));
            }
        }

        // De abajo arriba: acciones, detalles y título.
        let bar_y = row_bottom - ROW_SELECTED - 86.0;
        let column = COLUMN.min(area.width() * 0.44);
        let title = self.game_title(&game);
        let title_bottom = bar_y - 66.0;
        let room = (title_bottom - area.top()).max(40.0);
        let max_size = (room / 2.6).clamp(32.0, 92.0);
        let size = scene::fitting_size(&painter, &title, poster, column, 2, max_size, 32.0);
        let galley = painter.layout(title, poster(size), theme::text(), column);
        painter.galley(
            Pos2::new(area.left() + MARGIN, title_bottom - galley.size().y),
            galley,
            theme::text(),
        );

        let installed = self.is_installed(system);
        let (has_auto_state, has_srm) = self.cached_game_save_status(system, &game);
        let mut launch_fresh = false;
        let play = Rect::from_min_size(
            Pos2::new(area.left() + MARGIN, bar_y),
            Vec2::new(if installed { 176.0 } else { 220.0 }, 56.0),
        );
        let label = if !installed {
            "Instalar y jugar"
        } else if has_auto_state {
            "Continuar"
        } else {
            "Jugar"
        };
        let play_focused = bottom_focus == Some(BottomAction::PlayOrInstall);
        if theme::light_button(
            ui,
            play,
            label,
            egui::Id::unique("play"),
            light,
            play_focused,
            self.session.is_none(),
        )
        .clicked()
            || run_bottom == Some(BottomAction::PlayOrInstall)
        {
            to_launch = Some(game.clone());
        }

        let mut next_x = play.right() + 14.0;
        let confirming = self.system_view.confirm_delete == Some(game.id);
        if installed && has_auto_state && !confirming && self.session.is_none() {
            let fresh_rect =
                Rect::from_min_size(Pos2::new(next_x, bar_y + 9.0), Vec2::new(136.0, 38.0));
            if header_pill(
                ui,
                &painter,
                fresh_rect,
                "Desde el inicio",
                false,
                bottom_focus == Some(BottomAction::LaunchFresh),
                egui::Id::unique("sys-launch-fresh"),
            ) || run_bottom == Some(BottomAction::LaunchFresh)
            {
                launch_fresh = true;
            }
            next_x = fresh_rect.right() + 10.0;
        }

        let mut to_delete = false;
        if self.system_view.confirm_delete == Some(game.id) {
            let confirm =
                Rect::from_min_size(Pos2::new(next_x, bar_y + 9.0), Vec2::new(142.0, 38.0));
            let focused = bottom_focus == Some(BottomAction::ConfirmDelete);
            to_delete = action_pill(
                ui,
                &painter,
                confirm,
                "Sí, eliminarlo",
                true,
                focused,
                egui::Id::unique("sys-del-confirm"),
            ) || run_bottom == Some(BottomAction::ConfirmDelete);
            let cancel = Rect::from_min_size(
                Pos2::new(confirm.right() + 10.0, bar_y + 9.0),
                Vec2::new(96.0, 38.0),
            );
            let focused = bottom_focus == Some(BottomAction::CancelDelete);
            if action_pill(
                ui,
                &painter,
                cancel,
                "Cancelar",
                false,
                focused,
                egui::Id::unique("sys-del-cancel"),
            ) || run_bottom == Some(BottomAction::CancelDelete)
            {
                self.system_view.confirm_delete = None;
                self.system_view.focus = SystemFocus::Games;
            }
        } else {
            let delete = Rect::from_min_size(Pos2::new(next_x, bar_y + 9.0), Vec2::new(98.0, 38.0));
            let focused = bottom_focus == Some(BottomAction::StartDelete);
            if action_pill(
                ui,
                &painter,
                delete,
                "Eliminar",
                false,
                focused,
                egui::Id::unique("sys-del-btn"),
            ) || run_bottom == Some(BottomAction::StartDelete)
            {
                self.system_view.confirm_delete = Some(game.id);
            }
        }

        // Metadatos limpios estilo consola (formato + motor/compatibilidad + tamaño, cero rutas).
        let palette = theme::palette(system);
        let info_x = area.left() + MARGIN;
        let info_y = bar_y - 62.0;
        let info_right = info_x + column;
        let fmt_badge = game_format_label(&game.path);
        let badge_w = (fmt_badge.len() as f32 * 8.5 + 20.0).max(46.0);
        let badge_rect = Rect::from_min_size(Pos2::new(info_x, info_y), Vec2::new(badge_w, 24.0));
        painter.rect_filled(badge_rect, theme::CORNER, palette.top.gamma_multiply(0.22));
        painter.rect_stroke(
            badge_rect,
            theme::CORNER,
            Stroke::new(1.0, palette.top.gamma_multiply(0.65)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            &fmt_badge,
            font(12.0),
            theme::text(),
        );

        let mut meta_x = badge_rect.right() + 10.0;
        let arcade_audit = if system == System::Arcade {
            let audit = self.cached_arcade_audit(&game);
            let preferred = game
                .preferred_core
                .as_deref()
                .map(ArcadeEngine::from_id)
                .unwrap_or(ArcadeEngine::Auto);
            let eng_label = if preferred == ArcadeEngine::Auto {
                format!("Motor: Auto ({})", audit.engine.label())
            } else {
                format!("Motor: {}", preferred.label())
            };
            let eng_w = (eng_label.len() as f32 * 7.2 + 22.0).clamp(112.0, 210.0);
            let eng_rect = Rect::from_min_size(Pos2::new(meta_x, info_y), Vec2::new(eng_w, 24.0));
            let eng_resp = ui.interact(
                eng_rect,
                egui::Id::unique(("arcade-eng-pill", game.id)),
                Sense::click(),
            );
            let eng_hover = ui
                .ctx()
                .animate_bool_with_time(eng_resp.id, eng_resp.hovered(), 0.12);
            let eng_focused = bottom_focus == Some(BottomAction::CycleArcadeEngine);
            painter.rect_filled(
                eng_rect,
                theme::CORNER,
                theme::lerp_color(theme::surface(), theme::surface_hi(), eng_hover),
            );
            painter.rect_stroke(
                eng_rect,
                theme::CORNER,
                Stroke::new(
                    if eng_focused { 2.0 } else { 1.0 },
                    if eng_focused {
                        theme::accent()
                    } else {
                        theme::accent().gamma_multiply(0.45 + 0.35 * eng_hover)
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                eng_rect.center(),
                Align2::CENTER_CENTER,
                &eng_label,
                font(11.5),
                theme::text(),
            );
            if eng_resp.clicked() || run_bottom == Some(BottomAction::CycleArcadeEngine) {
                self.set_game_preferred_core(game.id, preferred.next_cycle());
            }
            meta_x = eng_rect.right() + 10.0;
            Some(audit)
        } else {
            if matches!(system, System::Ps3 | System::Ps4)
                && let Some(compat) = self.compat.get(system, game.serial.as_deref())
            {
                let (c_label, c_col) = match compat.tier {
                    CompatTier::Playable => (compat.tier.label_es(), theme::accent()),
                    CompatTier::Ingame => {
                        (compat.tier.label_es(), Color32::from_rgb(0x4C, 0xC9, 0xF0))
                    }
                    CompatTier::MenusOrIntro => (compat.tier.label_es(), theme::WARN),
                    CompatTier::Broken => (compat.tier.label_es(), theme::DANGER),
                    CompatTier::Unknown => (compat.tier.label_es(), theme::muted()),
                };
                let cw = (c_label.len() as f32 * 7.5 + 18.0).max(74.0);
                let crect = Rect::from_min_size(Pos2::new(meta_x, info_y), Vec2::new(cw, 24.0));
                painter.rect_filled(crect, theme::CORNER, c_col.gamma_multiply(0.18));
                painter.rect_stroke(
                    crect,
                    theme::CORNER,
                    Stroke::new(1.0, c_col.gamma_multiply(0.65)),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    crect.center(),
                    Align2::CENTER_CENTER,
                    c_label,
                    font(11.5),
                    c_col,
                );
                meta_x = crect.right() + 10.0;
            }
            None
        };

        let size_str = format_bytes(game.size);
        let right_meta = match game.serial.as_deref() {
            Some(serial) if !serial.is_empty() && matches!(system, System::Ps3 | System::Ps4) => {
                format!("{size_str}  ·  {serial}")
            }
            _ => size_str,
        };
        let rem_w = (info_right - meta_x).max(40.0);
        let summary = theme::elide(&painter, &right_meta, &font(15.0), rem_w);
        painter.text(
            Pos2::new(meta_x, badge_rect.center().y),
            Align2::LEFT_CENTER,
            summary,
            font(15.0),
            theme::text(),
        );

        let (sub_text, sub_color) = if let Some(audit) = arcade_audit
            && audit.status != AuditStatus::Ready
        {
            let col = if matches!(
                audit.status,
                AuditStatus::MissingBios(_) | AuditStatus::MissingParent(_)
            ) {
                theme::WARN
            } else {
                theme::muted()
            };
            (audit.summary, col)
        } else if system.has_save_states() {
            let txt = if has_auto_state || has_srm {
                "Progreso guardado  ·  F pantalla completa  ·  F5 guardar / F7 cargar"
            } else {
                "Guardado automático activo  ·  F pantalla completa  ·  F5 guardar / F7 cargar"
            };
            (
                txt.to_owned(),
                if has_auto_state || has_srm {
                    theme::accent()
                } else {
                    theme::muted()
                },
            )
        } else {
            (
                "El progreso se guarda desde el propio juego  ·  F pantalla completa".to_owned(),
                theme::muted(),
            )
        };
        let sub = theme::elide(&painter, &sub_text, &font(13.0), column);
        painter.text(
            Pos2::new(info_x, info_y + 40.0),
            Align2::LEFT_CENTER,
            sub,
            font(13.0),
            sub_color,
        );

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

pub(super) fn header_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    accent_border: bool,
    focused: bool,
    id: egui::Id,
) -> bool {
    let _ = (painter, accent_border);
    theme::flat_button(ui, rect, label, theme::Look::Plain, false, focused, id).clicked()
}

fn action_pill(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: Rect,
    label: &str,
    danger_solid: bool,
    focused: bool,
    id: egui::Id,
) -> bool {
    let _ = painter;
    let look = if danger_solid {
        theme::Look::Danger
    } else {
        theme::Look::Plain
    };
    theme::flat_button(ui, rect, label, look, false, focused, id).clicked()
}

fn vault_progress_card(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    fraction: Option<f32>,
    time: f64,
) -> f32 {
    painter.rect_filled(rect, theme::CORNER, theme::surface());
    painter.rect_stroke(
        rect,
        theme::CORNER,
        Stroke::new(1.0, theme::accent().gamma_multiply(0.45)),
        egui::StrokeKind::Inside,
    );
    let left = rect.left() + 22.0;
    let label = theme::elide(painter, text, &font(15.0), rect.width() - 44.0);
    painter.text(
        Pos2::new(left, rect.top() + 16.0),
        Align2::LEFT_TOP,
        label,
        font(15.0),
        theme::text(),
    );
    let bar = Rect::from_min_size(
        Pos2::new(left, rect.bottom() - 20.0),
        Vec2::new(rect.width() - 44.0, 7.0),
    );
    theme::progress_bar(painter, bar, fraction, time);
    rect.bottom()
}

fn note_card(painter: &egui::Painter, rect: Rect, text: &str) -> f32 {
    let galley = painter.layout(
        text.to_owned(),
        font(14.0),
        theme::text(),
        rect.width() - 84.0,
    );
    let height = galley.size().y + 32.0;
    let card = Rect::from_min_size(rect.min, Vec2::new(rect.width(), height));
    painter.rect_filled(card, theme::CORNER, theme::surface());
    let icon = Pos2::new(card.left() + 32.0, card.top() + 26.0);
    painter.circle_stroke(icon, 10.0, Stroke::new(1.8, theme::WARN));
    painter.text(icon, Align2::CENTER_CENTER, "i", font(13.0), theme::WARN);
    painter.galley(
        Pos2::new(card.left() + 58.0, card.top() + 16.0),
        galley,
        theme::text(),
    );
    card.bottom()
}
