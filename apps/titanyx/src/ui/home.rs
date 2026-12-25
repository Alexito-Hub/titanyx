//! Inicio: tu cuarto de noche. Cada cosa del cuarto lleva a un sitio (la tele
//! sigue con el último juego, el estante abre la biblioteca…) y la cámara se
//! acerca a lo que tocas. La tele muestra la portada de tu último juego.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Vec2};
use titanyx_launcher::System;

use super::scene::{self, Backdrop, ROOM_CAMERA};
use super::settings::{SettingsFocus, SettingsTab};
use super::theme;
use crate::installs::InstallState;
use crate::nav::Nav;
use crate::{App, Screen};

/// Luz cálida de la tele y del botón principal.
const LAMP: Color32 = Color32::from_rgb(0xFF, 0xC4, 0x6B);
const CREAM: Color32 = Color32::from_rgb(0xFB, 0xF3, 0xE6);
/// Lo que tarda la cámara en acercarse.
const ZOOM_SECONDS: f64 = 0.42;
/// Velocidad a la que se escribe el cuadro de texto.
const LETTERS_PER_SECOND: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Spot {
    #[default]
    Tv,
    Shelf,
    Cabinet,
    Console,
    Pad,
    Lamp,
    Posters,
    Bed,
}

impl Spot {
    const ALL: [Spot; 8] = [
        Spot::Cabinet,
        Spot::Posters,
        Spot::Shelf,
        Spot::Tv,
        Spot::Lamp,
        Spot::Console,
        Spot::Bed,
        Spot::Pad,
    ];

    fn label(self) -> &'static str {
        match self {
            Spot::Tv => "Jugar",
            Spot::Shelf => "Mis juegos",
            Spot::Cabinet => "Arcade",
            Spot::Console => "Consolas",
            Spot::Pad => "Controles",
            Spot::Lamp => "Ajustes",
            Spot::Posters => "Plugins",
            Spot::Bed => "Salir",
        }
    }

    /// Centro del objeto sobre el render, en unidades de su alto.
    fn place(self) -> Vec2 {
        match self {
            Spot::Tv => Vec2::new(1.408, 0.403),
            Spot::Shelf => Vec2::new(1.606, 0.484),
            Spot::Cabinet => Vec2::new(1.156, 0.352),
            Spot::Console => Vec2::new(1.335, 0.478),
            Spot::Pad => Vec2::new(1.176, 0.645),
            Spot::Lamp => Vec2::new(0.952, 0.500),
            Spot::Posters => Vec2::new(1.380, 0.230),
            Spot::Bed => Vec2::new(0.873, 0.598),
        }
    }

    /// Su número en `cuarto-objetos.png`.
    fn object(self) -> u8 {
        match self {
            Spot::Tv => 1,
            Spot::Posters => 2,
            Spot::Shelf => 3,
            Spot::Cabinet => 4,
            Spot::Lamp => 5,
            Spot::Console => 6,
            Spot::Pad => 7,
            Spot::Bed => 8,
        }
    }

    /// El objeto más cercano en esa dirección (flechas y mando).
    fn toward(self, nav: Nav) -> Spot {
        let from = self.place();
        let score = |spot: Spot| {
            let d = spot.place() - from;
            let (along, across) = match nav {
                Nav::Left => (-d.x, d.y),
                Nav::Right => (d.x, d.y),
                Nav::Up => (-d.y, d.x),
                _ => (d.y, d.x),
            };
            (along > 0.04).then_some(along + across.abs() * 2.0)
        };
        Spot::ALL
            .into_iter()
            .filter(|&spot| spot != self)
            .filter_map(|spot| score(spot).map(|s| (spot, s)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(self, |(spot, _)| spot)
    }
}

impl App {
    pub fn home_screen(&mut self, ui: &mut egui::Ui, navs: &[Nav]) {
        let ctx = ui.ctx().clone();
        let area = ui.max_rect();
        let time = ui.input(|i| i.time);
        let mut chosen = None;
        for &nav in navs {
            match nav {
                Nav::Left | Nav::Right | Nav::Up | Nav::Down => {
                    self.home.spot = self.home.spot.toward(nav)
                }
                Nav::Confirm => chosen = Some(self.home.spot),
                _ => {}
            }
        }

        // La cámara se acerca al objeto y, al llegar, se abre su pantalla.
        let approach = self.home.zoom.map(|(spot, since)| {
            ctx.request_repaint();
            (spot, ((time - since) / ZOOM_SECONDS).clamp(0.0, 1.0) as f32)
        });
        if let Some((spot, progress)) = approach
            && progress >= 1.0
        {
            self.home.zoom = None;
            return self.run_spot(spot);
        }
        let mut image = scene::fit(self.window);
        if let Some((spot, progress)) = approach {
            let eased = progress * progress * (3.0 - 2.0 * progress);
            let object = image.min + spot.place() * image.height();
            let zoom = 1.0 + 1.1 * eased;
            let target = object + (area.center() - object) * eased;
            image = Rect::from_min_size(target + (image.min - object) * zoom, image.size() * zoom);
        }

        let painter = ui.painter().with_clip_rect(self.window);
        painter.rect_filled(self.window, 0, Color32::from_rgb(0x06, 0x05, 0x0C));
        if let Some(texture) = self.scenes.get(&ctx, Backdrop::Room) {
            scene::image(&painter, image, texture, Color32::WHITE);
            self.paint_tv(&painter, image, time);
            // La luz de la tele parpadea muy despacio (~12 imágenes por segundo).
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if let Some((_, progress)) = approach {
            painter.rect_filled(
                self.window,
                0,
                Color32::from_black_alpha((170.0 * progress.powi(2)) as u8),
            );
            return;
        }

        self.home_welcome(ui, area);

        // El ratón señala el objeto por su silueta exacta.
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let room = ui.interact(area, egui::Id::unique("cuarto"), Sense::click());
        let map = self.room_map.get_or_insert_with(scene::RoomMap::load);
        let under = pointer
            .filter(|_| room.hovered())
            .and_then(|p| map.object_at((p - image.min) / image.size()))
            .and_then(|object| Spot::ALL.into_iter().find(|s| s.object() == object));
        if let Some(spot) = under {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            if ctx.input(|i| i.pointer.is_moving()) {
                self.home.spot = spot;
            }
            if room.clicked() {
                self.home.spot = spot;
                chosen = Some(spot);
            }
        }

        let spot = self.home.spot;
        if self.home.speaking.is_none_or(|(s, _)| s != spot) {
            self.home.speaking = Some((spot, time));
        }
        let since = self.home.speaking.map_or(time, |(_, since)| since);
        if self
            .home
            .highlight
            .as_ref()
            .is_none_or(|(s, ..)| *s != spot)
            && let Some((light, place)) = map.highlight(spot.object())
        {
            let texture = ctx.load_texture("silueta", light, egui::TextureOptions::LINEAR);
            self.home.highlight = Some((spot, texture, place));
        }
        if let Some((_, texture, place)) = &self.home.highlight {
            let at = |p: Pos2| image.min + p.to_vec2() * image.size();
            let rect = Rect::from_min_max(at(place.min), at(place.max));
            let breath = 0.88 + 0.12 * (time * 3.0).sin() as f32;
            let light = scene::additive(LAMP, breath);
            scene::image(&painter, rect, texture.id(), light);
            let typed = ((time - since) * LETTERS_PER_SECOND) as usize;
            let (title, body) = (spot.label(), self.spot_text(spot));
            if typed < title.chars().count() + body.chars().count() {
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            // Se descuenta el halo para salir del borde del objeto.
            let object = rect.shrink(26.0 * image.height() / 800.0);
            scene::speech(&painter, area, object, title, &body, typed, LAMP);
        }
        if let Some(spot) = chosen {
            self.home.zoom = Some((spot, time));
            ctx.request_repaint();
        }
    }

    /// Portada del último juego en la tele, con el resplandor sobre el suelo.
    fn paint_tv(&mut self, painter: &egui::Painter, image: Rect, time: f64) {
        let corner =
            |u: f32, v: f32| ROOM_CAMERA.project(image, [-1.36 + 2.72 * u, 3.33, 2.51 - 1.54 * v]);
        let mut light = Color32::from_rgb(0xFF, 0x8C, 0x50);
        if let Some(path) = self.recent.as_ref().and_then(|g| g.boxart.clone())
            && let Some(art) = self.cover_art.get(painter.ctx(), &path)
        {
            light = art.lights[0];
            painter.add(scene::warped(None, Rect::ZERO, corner, |_| Color32::BLACK));
            let screen = Vec2::new(2.72, 1.54);
            let uv = theme::cover_uv(art.glow.resolution_vec2(), screen);
            painter.add(scene::warped(Some(art.glow.id()), uv, corner, |_| {
                Color32::from_gray(150)
            }));
            // La portada entera, centrada en la pantalla.
            let cover = art.cover.resolution_vec2();
            let width = (cover.x / cover.y * screen.y / screen.x).min(1.0);
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let centered = |u: f32, v: f32| corner(0.5 + (u - 0.5) * width, v);
            painter.add(scene::warped(Some(art.cover.id()), whole, centered, |_| {
                Color32::from_gray(235)
            }));
        }
        let t = time as f32;
        let flicker = 0.17 + 0.05 * (t * 1.7).sin() * (t * 0.9 + 1.0).sin();
        let floor = image.min + Vec2::new(1.30, 0.60) * image.height();
        scene::glow(
            painter,
            floor,
            Vec2::new(0.34, 0.24) * image.height(),
            light,
            flicker,
        );
    }

    /// Lo que dice el cuadro de texto de cada objeto.
    fn spot_text(&self, spot: Spot) -> String {
        let plural = |n: u32| {
            if n == 1 {
                "1 juego".to_owned()
            } else {
                format!("{n} juegos")
            }
        };
        match spot {
            Spot::Tv => match &self.recent {
                Some(game) => format!("Te quedaste en {}. ¿Seguimos?", self.game_title(game)),
                None if self.total_games() > 0 => "Elige un juego y empezamos.".to_owned(),
                None => "Todavía no hay juegos. Carga el primero desde la consola.".to_owned(),
            },
            Spot::Shelf => match self.total_games() {
                0 => "El estante está vacío. Aquí irán tus juegos.".to_owned(),
                n => format!("Tienes {} en el estante.", plural(n)),
            },
            Spot::Cabinet => match self.count(System::Arcade) {
                0 => "La recreativa espera su primer juego.".to_owned(),
                n => format!("{}. Y sin gastar monedas.", plural(n)),
            },
            Spot::Console => format!("Elige entre {} consolas.", System::ALL.len()),
            Spot::Pad => match self.gamepad.connected() {
                0 => "Cambia las teclas o conecta un mando.".to_owned(),
                1 => "Hay un mando conectado. Cambia sus botones.".to_owned(),
                n => format!("Hay {n} mandos conectados. Cambia sus botones."),
            },
            Spot::Lamp => "Imagen, sonido y partidas guardadas.".to_owned(),
            Spot::Posters => "Añade temas y catálogos de juegos.".to_owned(),
            Spot::Bed => "Apagar Titanyx y a dormir.".to_owned(),
        }
    }

    /// Fondo de los menús: el cuarto, muy cerca del objeto que los abrió.
    pub fn room_backdrop(&mut self, ui: &mut egui::Ui, spot: Spot) {
        let window = self.window;
        let painter = ui.painter().with_clip_rect(window);
        painter.rect_filled(window, 0, theme::bg());
        let base = scene::fit(window);
        let zoom = 2.3;
        let object = spot.place() * base.height() * zoom;
        let target = window.min + window.size() * Vec2::new(0.74, 0.46);
        let image = Rect::from_min_size(target - object, base.size() * zoom);
        if let Some(texture) = self.scenes.get(ui.ctx(), Backdrop::Room) {
            scene::image(&painter, image, texture, Color32::from_gray(150));
        }
        let shade = theme::bg();
        painter.rect_filled(window, 0, shade.gamma_multiply(0.66));
        scene::horizontal_fade(
            &painter,
            window,
            shade.gamma_multiply(0.75),
            Color32::TRANSPARENT,
        );
    }

    fn home_welcome(&self, ui: &mut egui::Ui, area: Rect) {
        let painter = ui.painter();
        let left = area.left() + 56.0;
        let width = (area.width() * 0.17).clamp(150.0, 380.0);
        let title = "¿Qué jugamos hoy?";
        let size = scene::fitting_size(painter, title, theme::poster, width, 3, 84.0, 36.0);
        let height = painter
            .layout(title.to_owned(), theme::poster(size), CREAM, width)
            .size()
            .y;
        let origin = Vec2::new(left, area.bottom() - 76.0 - height);
        scene::warped_text(painter, title, theme::poster(size), CREAM, width, |p| {
            p + origin
        });
    }

    fn run_spot(&mut self, spot: Spot) {
        match spot {
            Spot::Tv => match self.recent.clone() {
                Some(game) => self.show_game(&game),
                None if self.total_games() > 0 => self.open_library(),
                None => self.screen = Screen::Consoles,
            },
            Spot::Shelf => self.open_library(),
            Spot::Cabinet => {
                self.home.selected = 0;
                self.open_system(System::Arcade);
            }
            Spot::Console => self.screen = Screen::Consoles,
            Spot::Pad => {
                self.settings_view.tab = SettingsTab::Controls;
                self.settings_view.focus = SettingsFocus::Tabs(2);
                self.open_settings();
            }
            Spot::Lamp => {
                self.settings_view.tab = SettingsTab::Video;
                self.settings_view.focus = SettingsFocus::Tabs(0);
                self.open_settings();
            }
            Spot::Posters => {
                self.plugins_view = Default::default();
                if !self.installed_local_plugins.is_empty() {
                    self.plugins_view.tab = crate::PluginsTab::Installed;
                }
                self.screen = Screen::Plugins;
                self.plugins.refresh();
            }
            Spot::Bed => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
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

fn engine_short_name(system: System) -> &'static str {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Con las flechas se llega a cualquier objeto desde la tele.
    #[test]
    fn every_spot_is_reachable_with_the_pad() {
        let mut reached = vec![Spot::Tv];
        let mut i = 0;
        while i < reached.len() {
            for nav in [Nav::Left, Nav::Right, Nav::Up, Nav::Down] {
                let next = reached[i].toward(nav);
                if !reached.contains(&next) {
                    reached.push(next);
                }
            }
            i += 1;
        }
        assert_eq!(reached.len(), Spot::ALL.len(), "{reached:?}");
    }
}
