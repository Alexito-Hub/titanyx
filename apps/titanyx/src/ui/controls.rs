//! Pestaña «Controles» de Ajustes: elegir consola y jugador, y asignar una
//! tecla o un botón del mando a cada botón de esa consola.

use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Key, Pos2, Rect, Sense, Stroke, Vec2};
use titanyx_ipc::controls::{MAX_PLAYERS, PadInput, PadTarget};
use titanyx_launcher::{System, WiiController};

use super::settings::{
    SettingsTab, cycle_slice, mark_focus, quiet_pill, segmented_row, setting_label, settings_card,
};
use super::theme::{self, font};
use crate::controls::{Device, Input, Scope, game_key, key_rejection};
use crate::{App, Screen};

/// Tiempo para pulsar algo antes de cancelar la asignación.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(6);
const PLAYERS: [usize; MAX_PLAYERS] = [0, 1, 2, 3];
const PLAYER_LABELS: [&str; MAX_PLAYERS] = ["Jugador 1", "Jugador 2", "Jugador 3", "Jugador 4"];

/// Elementos navegables antes de la lista de botones: consola, jugador y, en
/// la Wii, el tipo de mando.
fn first_row(scope: Scope) -> usize {
    if scope == Some(System::Wii) { 3 } else { 2 }
}

#[derive(Debug, Default)]
pub struct ControlsView {
    pub scope: Scope,
    pub player: usize,
    /// Columna con el foco al navegar con teclado o mando.
    pub column: Device,
    pub capture: Option<Capture>,
}

/// Asignación en curso: se espera a que el usuario pulse algo.
#[derive(Debug, Clone, Copy)]
pub struct Capture {
    target: PadTarget,
    device: Device,
    started: Instant,
    /// El botón que abrió la captura sigue pulsado: hasta que se suelte todo
    /// no se acepta nada del mando.
    armed: bool,
}

impl ControlsView {
    /// Elementos navegables: consola, jugador, un botón por fila y restablecer.
    pub fn item_count(&self) -> usize {
        first_row(self.scope)
            + groups(self.scope)
                .iter()
                .map(|(_, targets)| targets.len())
                .sum::<usize>()
            + 1
    }
}

impl App {
    /// Atiende la asignación en curso. Devuelve `true` si había una: entonces
    /// las pulsaciones son para ella y no para navegar.
    pub fn poll_control_capture(&mut self) -> bool {
        let Some(mut capture) = self.controls_view.capture else {
            return false;
        };
        if self.screen != Screen::Settings || self.settings_view.tab != SettingsTab::Controls {
            self.controls_view.capture = None;
            return false;
        }
        self.ctx.request_repaint_after(Duration::from_millis(16));

        // Tab mueve el foco de egui y Enter pulsaría lo enfocado: aquí no toca.
        self.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let key = self.ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(game_key(*key, *physical_key)),
                _ => None,
            })
        });
        // Se lee siempre: así lo pulsado en el mando no se acumula para después.
        let pad = self.gamepad.capture_input();

        if key == Some(Key::Escape) || capture.started.elapsed() > CAPTURE_TIMEOUT {
            self.controls_view.capture = None;
            self.status = "Asignación cancelada".to_owned();
            return true;
        }
        let chosen = match capture.device {
            Device::Keyboard => match key.map(|key| (key, key_rejection(key))) {
                Some((_, Some(reason))) => {
                    self.status = reason.to_owned();
                    None
                }
                Some((key, None)) => Some(Input::Key(key)),
                None => None,
            },
            Device::Gamepad => {
                capture.armed |= pad.is_none();
                self.controls_view.capture = Some(capture);
                pad.filter(|_| capture.armed).map(Input::Pad)
            }
        };
        if let Some(input) = chosen {
            self.controls_view.capture = None;
            self.assign_control(capture.target, input);
        }
        true
    }

    fn assign_control(&mut self, target: PadTarget, input: Input) {
        let (scope, player) = (self.controls_view.scope, self.controls_view.player);
        self.controls.assign(scope, player, target, input);
        let mut message = format!(
            "«{}» ahora es {}",
            self.target_name(target),
            input_label(input)
        );
        if let Input::Key(key) = input
            && let Some(other) = self.controls.other_player_with_key(scope, player, key)
        {
            message += &format!(" · Ojo: el {} también usa esa tecla", PLAYER_LABELS[other]);
        }
        self.save_controls(message);
    }

    fn target_name(&self, target: PadTarget) -> &'static str {
        target_label(
            self.controls_view.scope,
            self.controls.wii_controller(),
            target,
        )
    }

    fn save_controls(&mut self, message: String) {
        self.status = match self.controls.save() {
            Ok(()) => message,
            Err(error) => format!("No se pudieron guardar los controles: {error}"),
        };
    }

    fn begin_capture(&mut self, target: PadTarget, device: Device) {
        if device == Device::Gamepad && self.gamepad.connected() == 0 {
            self.status = "Conecta un mando para asignar sus botones".to_owned();
            return;
        }
        self.controls_view.capture = Some(Capture {
            target,
            device,
            started: Instant::now(),
            armed: false,
        });
    }

    pub(super) fn settings_tab_controls(
        &mut self,
        ui: &mut egui::Ui,
        focused_item: Option<usize>,
        nav_delta: Option<isize>,
        nav_clear: bool,
        scrolled: bool,
    ) {
        settings_card(
            ui,
            "Consola y jugador",
            "Lo que cambies en «Todas» vale para cada consola que no tenga su propio cambio.",
            |ui| {
                let scopes: Vec<Scope> = std::iter::once(None)
                    .chain(System::ALL.into_iter().map(Some))
                    .collect();
                if focused_item == Some(0)
                    && let Some(delta) = nav_delta
                {
                    self.controls_view.scope = cycle_slice(
                        &scopes,
                        self.controls_view.scope,
                        if delta == 0 { 1 } else { delta },
                    );
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "controls-scope",
                    &scopes,
                    self.controls_view.scope,
                    |scope| scope.map_or("Todas", System::label),
                );
                mark_focus(ui, rect, focused_item == Some(0), scrolled, 20.0);
                if let Some(scope) = picked {
                    self.controls_view.scope = scope;
                    self.controls_view.capture = None;
                }

                ui.add_space(12.0);
                if focused_item == Some(1)
                    && let Some(delta) = nav_delta
                {
                    self.controls_view.player = cycle_slice(
                        &PLAYERS,
                        self.controls_view.player,
                        if delta == 0 { 1 } else { delta },
                    );
                }
                let (picked, rect) = segmented_row(
                    ui,
                    "controls-player",
                    &PLAYERS,
                    self.controls_view.player,
                    |player| PLAYER_LABELS[player],
                );
                mark_focus(ui, rect, focused_item == Some(1), scrolled, 20.0);
                if let Some(player) = picked {
                    self.controls_view.player = player;
                    self.controls_view.capture = None;
                }

                if self.controls_view.scope == Some(System::Wii) {
                    ui.add_space(12.0);
                    let current = self.controls.wii_controller();
                    let mut chosen = None;
                    if focused_item == Some(2)
                        && let Some(delta) = nav_delta
                    {
                        chosen = Some(cycle_slice(
                            &WiiController::ALL,
                            current,
                            if delta == 0 { 1 } else { delta },
                        ));
                    }
                    let (picked, rect) = segmented_row(
                        ui,
                        "controls-wii",
                        &WiiController::ALL,
                        current,
                        WiiController::label,
                    );
                    mark_focus(ui, rect, focused_item == Some(2), scrolled, 20.0);
                    if let Some(controller) = picked.or(chosen) {
                        self.controls.set_wii_controller(controller);
                        self.save_controls(format!(
                            "Los juegos de Wii usarán: {}",
                            controller.label()
                        ));
                    }
                }

                ui.add_space(8.0);
                let pads = match self.gamepad.connected() {
                    0 => "Ningún mando conectado".to_owned(),
                    1 => "1 mando conectado: es el del Jugador 1".to_owned(),
                    n => format!("{n} mandos conectados: se reparten por orden de conexión"),
                };
                ui.label(
                    egui::RichText::new(pads)
                        .font(font(13.0))
                        .color(theme::accent()),
                );
            },
        );

        ui.add_space(14.0);

        settings_card(
            ui,
            "Botones",
            "Elige una casilla y pulsa la tecla o el botón que quieras. Clic derecho o Supr la deja sin asignar.",
            |ui| self.controls_table(ui, focused_item, nav_delta, nav_clear, scrolled),
        );

        ui.add_space(14.0);
        let note = "Teclas fijas durante la partida: Esc pausa, F5 guarda, F7 carga y F11 cambia a pantalla completa (F también, si no la asignas).";
        ui.label(
            egui::RichText::new(note)
                .font(font(13.0))
                .color(theme::muted()),
        );
    }

    fn controls_table(
        &mut self,
        ui: &mut egui::Ui,
        focused_item: Option<usize>,
        nav_delta: Option<isize>,
        nav_clear: bool,
        scrolled: bool,
    ) {
        let (scope, player) = (self.controls_view.scope, self.controls_view.player);
        let mut item = first_row(scope);
        let wii = self.controls.wii_controller();

        let (header, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
        for (device, title) in [(Device::Keyboard, "Teclado"), (Device::Gamepad, "Mando")] {
            let cell = cell_rect(header, device);
            ui.painter().text(
                cell.center(),
                Align2::CENTER_CENTER,
                title,
                font(13.0),
                theme::muted(),
            );
        }

        for (title, targets) in groups(scope) {
            ui.add_space(6.0);
            setting_label(ui, title);
            for &target in targets {
                let focused = focused_item == Some(item);
                if focused {
                    match nav_delta {
                        Some(-1) => self.controls_view.column = Device::Keyboard,
                        Some(1) => self.controls_view.column = Device::Gamepad,
                        Some(0) => self.begin_capture(target, self.controls_view.column),
                        _ => {}
                    }
                    if nav_clear {
                        self.clear_control(target, self.controls_view.column);
                    }
                }
                let (row, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                let painter = ui.painter().clone();
                painter.rect_filled(row, theme::CORNER, theme::bg().gamma_multiply(0.65));
                painter.text(
                    Pos2::new(row.left() + 16.0, row.center().y),
                    Align2::LEFT_CENTER,
                    target_label(scope, wii, target),
                    font(14.5),
                    theme::text(),
                );
                for device in [Device::Keyboard, Device::Gamepad] {
                    let cell = cell_rect(row, device).shrink2(Vec2::new(4.0, 5.0));
                    let response = ui.interact(
                        cell,
                        egui::Id::unique(("control-cell", target, device == Device::Gamepad)),
                        Sense::click(),
                    );
                    let waiting = self
                        .controls_view
                        .capture
                        .is_some_and(|c| c.target == target && c.device == device);
                    let hover =
                        ui.ctx()
                            .animate_bool_with_time(response.id, response.hovered(), 0.12);
                    painter.rect_filled(
                        cell,
                        theme::CORNER,
                        theme::lerp_color(theme::surface(), theme::surface_hi(), hover),
                    );
                    let (text, ink, border) = if waiting {
                        let prompt = if device == Device::Keyboard {
                            "Pulsa una tecla…"
                        } else {
                            "Pulsa un botón…"
                        };
                        (prompt.to_owned(), theme::accent(), theme::accent())
                    } else {
                        let inputs = self.controls.inputs(scope, player, device, target);
                        let changed = self.controls.is_changed(scope, player, device, target);
                        let empty = inputs.is_empty();
                        let text = if empty {
                            "Sin asignar".to_owned()
                        } else {
                            inputs
                                .into_iter()
                                .map(input_label)
                                .collect::<Vec<_>>()
                                .join(" · ")
                        };
                        let ink = if changed {
                            theme::accent()
                        } else if empty {
                            theme::muted()
                        } else {
                            theme::text()
                        };
                        (text, ink, theme::line())
                    };
                    painter.rect_stroke(
                        cell,
                        theme::CORNER,
                        Stroke::new(1.0, border),
                        egui::StrokeKind::Inside,
                    );
                    let text = theme::elide(&painter, &text, &font(13.5), cell.width() - 16.0);
                    painter.text(cell.center(), Align2::CENTER_CENTER, text, font(13.5), ink);
                    mark_focus(
                        ui,
                        cell,
                        focused && self.controls_view.column == device,
                        scrolled,
                        10.0,
                    );
                    if response.clicked() {
                        self.begin_capture(target, device);
                    } else if response.secondary_clicked() {
                        self.clear_control(target, device);
                    }
                }
                ui.add_space(4.0);
                item += 1;
            }
        }

        ui.add_space(10.0);
        let (area, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
        let button = Rect::from_min_size(area.min, Vec2::new(250.0, 34.0));
        let label = format!("Restablecer {}", PLAYER_LABELS[player]);
        let painter = ui.painter().clone();
        let clicked = quiet_pill(
            ui,
            &painter,
            button,
            &label,
            egui::Id::unique("controls-reset"),
        );
        mark_focus(ui, button, focused_item == Some(item), scrolled, 17.0);
        if clicked || (focused_item == Some(item) && nav_delta == Some(0)) {
            if self.controls.has_changes(scope, player) {
                self.controls.reset(scope, player);
                self.controls_view.capture = None;
                let place = scope.map_or("todas las consolas", System::label);
                self.save_controls(format!(
                    "Controles restablecidos: {} en {place}",
                    PLAYER_LABELS[player]
                ));
            } else {
                self.status = "No hay cambios que restablecer aquí".to_owned();
            }
        }
    }

    fn clear_control(&mut self, target: PadTarget, device: Device) {
        let (scope, player) = (self.controls_view.scope, self.controls_view.player);
        self.controls_view.capture = None;
        self.controls.clear(scope, player, device, target);
        self.save_controls(format!("«{}» queda sin asignar", self.target_name(target)));
    }
}

/// Casilla de un dispositivo en una fila: el nombre ocupa el 30 % izquierdo.
fn cell_rect(row: Rect, device: Device) -> Rect {
    let width = row.width() * 0.35;
    let left = row.left()
        + row.width() * 0.30
        + if device == Device::Gamepad {
            width
        } else {
            0.0
        };
    Rect::from_min_size(Pos2::new(left, row.top()), Vec2::new(width, row.height()))
}

type Group = (&'static str, &'static [PadTarget]);

/// Botones que tiene cada consola, en el orden en que se muestran.
fn groups(scope: Scope) -> Vec<Group> {
    use PadTarget as T;
    const DIRECTION: Group = ("Dirección", &[T::Up, T::Down, T::Left, T::Right]);
    const STICKS: Group = (
        "Sticks",
        &[
            T::LeftStickUp,
            T::LeftStickDown,
            T::LeftStickLeft,
            T::LeftStickRight,
            T::RightStickUp,
            T::RightStickDown,
            T::RightStickLeft,
            T::RightStickRight,
        ],
    );
    let buttons: &[T] = match scope {
        Some(System::Nes) => &[T::A, T::B, T::Start, T::Select],
        Some(System::GameBoyAdvance) => &[T::A, T::B, T::L, T::R, T::Start, T::Select],
        Some(System::Snes) => &[T::A, T::B, T::X, T::Y, T::L, T::R, T::Start, T::Select],
        Some(System::Arcade) => &[
            T::B,
            T::A,
            T::Y,
            T::X,
            T::L,
            T::R,
            T::L2,
            T::R2,
            T::Start,
            T::Select,
        ],
        Some(System::GameCube) => &[T::A, T::B, T::X, T::Y, T::R, T::L2, T::R2, T::Start],
        Some(System::Wii) => &[
            T::A,
            T::B,
            T::X,
            T::Y,
            T::L,
            T::R,
            T::L2,
            T::R2,
            T::Start,
            T::Select,
            T::R3,
        ],
        _ => &[
            T::B,
            T::A,
            T::Y,
            T::X,
            T::L,
            T::R,
            T::L2,
            T::R2,
            T::L3,
            T::R3,
            T::Start,
            T::Select,
        ],
    };
    let mut out = vec![DIRECTION, ("Botones", buttons)];
    if !matches!(
        scope,
        Some(System::Nes | System::Snes | System::GameBoyAdvance | System::Arcade)
    ) {
        out.push(STICKS);
    }
    out
}

/// Nombre del botón tal como lo llama cada consola.
fn target_label(scope: Scope, wii: WiiController, target: PadTarget) -> &'static str {
    use PadTarget as T;
    if let Some(label) = match scope {
        Some(System::Wii) if wii != WiiController::GameCube => wii_label(wii, target),
        Some(System::GameCube | System::Wii) => gamecube_label(target),
        Some(System::Ps4) if target == T::Start => Some("Options"),
        Some(System::Ps4) if target == T::Select => Some("Share"),
        Some(System::Arcade) if target == T::Select => Some("Moneda"),
        _ => None,
    } {
        return label;
    }
    let playstation = matches!(
        scope,
        Some(System::Ps1 | System::Ps2 | System::Ps3 | System::Ps4)
    );
    match target {
        T::Up => "Arriba",
        T::Down => "Abajo",
        T::Left => "Izquierda",
        T::Right => "Derecha",
        T::Start => "Start",
        T::Select => "Select",
        T::B if playstation => "Cruz",
        T::A if playstation => "Círculo",
        T::Y if playstation => "Cuadrado",
        T::X if playstation => "Triángulo",
        T::L if playstation => "L1",
        T::R if playstation => "R1",
        T::B if scope.is_none() => "B / Cruz",
        T::A if scope.is_none() => "A / Círculo",
        T::Y if scope.is_none() => "Y / Cuadrado",
        T::X if scope.is_none() => "X / Triángulo",
        T::L if scope.is_none() => "L / L1",
        T::R if scope.is_none() => "R / R1",
        T::B => "B",
        T::A => "A",
        T::Y => "Y",
        T::X => "X",
        T::L => "L",
        T::R => "R",
        T::L2 => "L2",
        T::R2 => "R2",
        T::L3 => "L3 (pulsar stick izquierdo)",
        T::R3 => "R3 (pulsar stick derecho)",
        T::LeftStickUp => "Stick izquierdo, arriba",
        T::LeftStickDown => "Stick izquierdo, abajo",
        T::LeftStickLeft => "Stick izquierdo, izquierda",
        T::LeftStickRight => "Stick izquierdo, derecha",
        T::RightStickUp => "Stick derecho, arriba",
        T::RightStickDown => "Stick derecho, abajo",
        T::RightStickLeft => "Stick derecho, izquierda",
        T::RightStickRight => "Stick derecho, derecha",
    }
}

/// Botones del mando de GameCube que no se llaman como los del RetroPad.
fn gamecube_label(target: PadTarget) -> Option<&'static str> {
    use PadTarget as T;
    Some(match target {
        T::R => "Z",
        T::L2 => "Gatillo L",
        T::R2 => "Gatillo R",
        T::RightStickUp => "Palanca C, arriba",
        T::RightStickDown => "Palanca C, abajo",
        T::RightStickLeft => "Palanca C, izquierda",
        T::RightStickRight => "Palanca C, derecha",
        _ => return None,
    })
}

/// Reparto que hace el núcleo de Dolphin con cada mando de Wii.
fn wii_label(controller: WiiController, target: PadTarget) -> Option<&'static str> {
    use PadTarget as T;
    use WiiController as W;
    Some(match (controller, target) {
        (_, T::R3) => "Home",
        (W::Classic, T::L) => "ZL",
        (W::Classic, T::R) => "ZR",
        (W::Classic, T::L2) => "L",
        (W::Classic, T::R2) => "R",
        (W::Nunchuk, T::X) => "C (Nunchuk)",
        (W::Nunchuk, T::Y) => "Z (Nunchuk)",
        (W::Nunchuk, T::L) => "−",
        (W::Nunchuk, T::R) => "+",
        (W::Nunchuk, T::Start) => "1",
        (W::Nunchuk, T::Select) => "2",
        (W::Nunchuk, T::L2) => "Agitar el Nunchuk",
        (W::Sideways, T::X) => "A",
        (W::Sideways, T::Y) => "B",
        (W::Sideways, T::B) => "1",
        (W::Sideways, T::A) => "2",
        (W::Upright, T::X) => "1",
        (W::Upright, T::Y) => "2",
        (W::Sideways | W::Upright, T::L | T::R | T::L2) => "Sin uso en este mando",
        (W::Nunchuk | W::Sideways | W::Upright, T::R2) => "Agitar el mando",
        (_, T::Start) => "+",
        (_, T::Select) => "−",
        (W::Nunchuk, T::RightStickUp) => "Puntero, arriba",
        (W::Nunchuk, T::RightStickDown) => "Puntero, abajo",
        (W::Nunchuk, T::RightStickLeft) => "Puntero, izquierda",
        (W::Nunchuk, T::RightStickRight) => "Puntero, derecha",
        (W::Sideways | W::Upright, T::LeftStickUp) => "Inclinar hacia delante",
        (W::Sideways | W::Upright, T::LeftStickDown) => "Inclinar hacia atrás",
        (W::Sideways | W::Upright, T::LeftStickLeft) => "Inclinar a la izquierda",
        (W::Sideways | W::Upright, T::LeftStickRight) => "Inclinar a la derecha",
        _ => return None,
    })
}

fn input_label(input: Input) -> &'static str {
    match input {
        Input::Key(key) => key_label(key),
        Input::Pad(pad) => pad_label(pad),
    }
}

fn key_label(key: Key) -> &'static str {
    match key {
        Key::ArrowUp => "Flecha arriba",
        Key::ArrowDown => "Flecha abajo",
        Key::ArrowLeft => "Flecha izquierda",
        Key::ArrowRight => "Flecha derecha",
        Key::Space => "Espacio",
        Key::Backspace => "Retroceso",
        Key::Delete => "Supr",
        Key::Insert => "Insert",
        Key::Home => "Inicio",
        Key::End => "Fin",
        Key::PageUp => "RePág",
        Key::PageDown => "AvPág",
        Key::ShiftLeft => "Mayús izq.",
        Key::ShiftRight => "Mayús der.",
        Key::CapsLock => "Bloq Mayús",
        Key::NumLock => "Bloq Num",
        Key::ScrollLock => "Bloq Despl",
        Key::PrintScreen => "Impr Pant",
        Key::Pause => "Pausa",
        Key::Menu => "Menú",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Semicolon => ";",
        Key::Colon => ":",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::IntlBackslash => "<",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Equals => "=",
        other => other.name(),
    }
}

/// Los botones se nombran como en Xbox y en PlayStation, porque cambian de
/// letra según el mando pero no de sitio.
fn pad_label(input: PadInput) -> &'static str {
    use PadInput as I;
    match input {
        I::South => "A / Cruz",
        I::East => "B / Círculo",
        I::West => "X / Cuadrado",
        I::North => "Y / Triángulo",
        I::Back => "Back / Select",
        I::Start => "Start",
        I::Guide => "Botón central",
        I::DpadUp => "Cruceta arriba",
        I::DpadDown => "Cruceta abajo",
        I::DpadLeft => "Cruceta izquierda",
        I::DpadRight => "Cruceta derecha",
        I::LeftShoulder => "LB / L1",
        I::RightShoulder => "RB / R1",
        I::LeftTrigger => "LT / L2",
        I::RightTrigger => "RT / R2",
        I::LeftStick => "Pulsar stick izq.",
        I::RightStick => "Pulsar stick der.",
        I::LeftStickUp => "Stick izq. arriba",
        I::LeftStickDown => "Stick izq. abajo",
        I::LeftStickLeft => "Stick izq. izquierda",
        I::LeftStickRight => "Stick izq. derecha",
        I::RightStickUp => "Stick der. arriba",
        I::RightStickDown => "Stick der. abajo",
        I::RightStickLeft => "Stick der. izquierda",
        I::RightStickRight => "Stick der. derecha",
        I::LeftPaddle1 => "Paleta izq. 1",
        I::LeftPaddle2 => "Paleta izq. 2",
        I::RightPaddle1 => "Paleta der. 1",
        I::RightPaddle2 => "Paleta der. 2",
        I::Touchpad => "Panel táctil",
        I::Misc1 => "Botón extra",
    }
}
