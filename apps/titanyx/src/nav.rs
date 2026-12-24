//! Navegación de la interfaz con teclado y mando (estilo consola).
//!
//! El mando se lee con SDL3 (solo el subsistema de gamepads). Mientras hay
//! un juego abierto, SDL se cierra para no competir por el mando con el
//! emulador, y se vuelve a abrir al salir.

use std::time::{Duration, Instant};

use eframe::egui;
use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, Gamepad};
use titanyx_ipc::controls::PadInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    Confirm,
    Back,
    /// Acción secundaria (p. ej. «Quitar»): Y/△ en el mando, Supr en el teclado.
    Secondary,
    /// Pestaña o filtro anterior (LB / L1 / RePág).
    PrevTab,
    /// Pestaña o filtro siguiente (RB / R1 / AvPág).
    NextTab,
}

/// Umbral del stick para contar como dirección.
const STICK_THRESHOLD: i16 = 18_000;
/// Repetición al mantener una dirección.
const REPEAT_DELAY: Duration = Duration::from_millis(380);
const REPEAT_EVERY: Duration = Duration::from_millis(110);

pub fn keyboard(ctx: &egui::Context) -> Vec<Nav> {
    if ctx.egui_wants_keyboard_input() {
        return Vec::new();
    }
    ctx.input(|input| {
        let mut out = Vec::new();
        let pressed = |key| input.key_pressed(key);
        if pressed(egui::Key::ArrowLeft) {
            out.push(Nav::Left);
        }
        if pressed(egui::Key::ArrowRight) {
            out.push(Nav::Right);
        }
        if pressed(egui::Key::ArrowUp) {
            out.push(Nav::Up);
        }
        if pressed(egui::Key::ArrowDown) {
            out.push(Nav::Down);
        }
        if pressed(egui::Key::Enter) || pressed(egui::Key::Space) {
            out.push(Nav::Confirm);
        }
        if pressed(egui::Key::Escape) || pressed(egui::Key::Backspace) {
            out.push(Nav::Back);
        }
        if pressed(egui::Key::Delete) {
            out.push(Nav::Secondary);
        }
        if pressed(egui::Key::PageUp) {
            out.push(Nav::PrevTab);
        }
        if pressed(egui::Key::PageDown) {
            out.push(Nav::NextTab);
        }
        out
    })
}

struct Sdl {
    _sdl: sdl3::Sdl,
    subsystem: sdl3::GamepadSubsystem,
    pump: sdl3::EventPump,
    pads: Vec<Gamepad>,
}

pub struct GamepadNav {
    sdl: Option<Sdl>,
    held: Option<(Nav, Instant)>,
    last_repeat: Instant,
    /// Tras asignar un botón en Ajustes, no se navega hasta soltarlo todo.
    wait_release: bool,
}

impl std::fmt::Debug for GamepadNav {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GamepadNav")
            .field("active", &self.sdl.is_some())
            .finish()
    }
}

impl GamepadNav {
    /// Debe crearse en el hilo de la UI (el primero que inicializa SDL).
    pub fn new() -> Self {
        let mut nav = Self {
            sdl: None,
            held: None,
            last_repeat: Instant::now(),
            wait_release: false,
        };
        // `TITANYX_NO_GAMEPAD=1`: sin mando (pruebas automáticas con teclado).
        if std::env::var_os("TITANYX_NO_GAMEPAD").is_none() {
            nav.resume();
        }
        nav
    }

    /// Mandos abiertos ahora mismo (para el indicador del inicio).
    pub fn connected(&self) -> usize {
        self.sdl.as_ref().map_or(0, |sdl| sdl.pads.len())
    }

    pub fn is_active(&self) -> bool {
        self.sdl.is_some()
    }

    /// Libera los mandos (se llama al lanzar un juego).
    pub fn suspend(&mut self) {
        self.sdl = None;
        self.held = None;
    }

    pub fn resume(&mut self) {
        if self.sdl.is_some() || std::env::var_os("TITANYX_NO_GAMEPAD").is_some() {
            return;
        }
        let init = || -> Result<Sdl, sdl3::Error> {
            let sdl = sdl3::init()?;
            let subsystem = sdl.gamepad()?;
            let pump = sdl.event_pump()?;
            Ok(Sdl {
                _sdl: sdl,
                subsystem,
                pump,
                pads: Vec::new(),
            })
        };
        match init() {
            Ok(sdl) => self.sdl = Some(sdl),
            Err(error) => tracing::warn!(%error, "navegación con mando no disponible"),
        }
    }

    /// Lo que se está pulsando en cualquier mando, para asignarlo a un botón.
    /// Sustituye a [`Self::poll`] mientras dura la asignación.
    pub fn capture_input(&mut self) -> Option<PadInput> {
        self.held = None;
        self.wait_release = true;
        let sdl = self.sdl.as_mut()?;
        for event in sdl.pump.poll_iter() {
            handle_hotplug(&event, &sdl.subsystem, &mut sdl.pads);
        }
        sdl.pads.iter().find_map(titanyx_input::pressed_input)
    }

    /// Lee eventos de SDL y los traduce a acciones de navegación.
    pub fn poll(&mut self, focused: bool) -> Vec<Nav> {
        if self.wait_release {
            self.wait_release = self.capture_input().is_some();
            return Vec::new();
        }
        let Some(sdl) = &mut self.sdl else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for event in sdl.pump.poll_iter() {
            handle_hotplug(&event, &sdl.subsystem, &mut sdl.pads);
            match event {
                Event::GamepadButtonDown { button, .. } if focused => {
                    let nav = match button {
                        Button::South => Some(Nav::Confirm),
                        Button::East => Some(Nav::Back),
                        Button::North => Some(Nav::Secondary),
                        Button::DPadLeft => Some(Nav::Left),
                        Button::DPadRight => Some(Nav::Right),
                        Button::DPadUp => Some(Nav::Up),
                        Button::DPadDown => Some(Nav::Down),
                        Button::LeftShoulder => Some(Nav::PrevTab),
                        Button::RightShoulder => Some(Nav::NextTab),
                        _ => None,
                    };
                    if let Some(nav) = nav {
                        out.push(nav);
                        if is_direction(nav) {
                            self.held = Some((nav, Instant::now()));
                        }
                    }
                }
                Event::GamepadButtonUp { button, .. } => {
                    if matches!(
                        button,
                        Button::DPadLeft | Button::DPadRight | Button::DPadUp | Button::DPadDown
                    ) {
                        self.held = None;
                    }
                }
                _ => {}
            }
        }

        // Stick izquierdo: dirección dominante, con la misma repetición.
        let stick = sdl.pads.iter().find_map(|pad| {
            let (x, y) = (pad.axis(Axis::LeftX), pad.axis(Axis::LeftY));
            if x.unsigned_abs() < STICK_THRESHOLD as u16
                && y.unsigned_abs() < STICK_THRESHOLD as u16
            {
                return None;
            }
            Some(if x.unsigned_abs() > y.unsigned_abs() {
                if x > 0 { Nav::Right } else { Nav::Left }
            } else if y > 0 {
                Nav::Down
            } else {
                Nav::Up
            })
        });
        match (stick, self.held) {
            (Some(nav), Some((held, _))) if nav == held => {}
            (Some(nav), _) if focused => {
                out.push(nav);
                self.held = Some((nav, Instant::now()));
            }
            (None, Some(_)) if !self.dpad_held() => self.held = None,
            _ => {}
        }

        // Repetición mientras se mantiene la dirección.
        if let Some((nav, since)) = self.held
            && focused
            && since.elapsed() > REPEAT_DELAY
            && self.last_repeat.elapsed() > REPEAT_EVERY
        {
            out.push(nav);
            self.last_repeat = Instant::now();
        }
        out
    }

    fn dpad_held(&self) -> bool {
        self.sdl.as_ref().is_some_and(|sdl| {
            sdl.pads.iter().any(|p| {
                [
                    Button::DPadLeft,
                    Button::DPadRight,
                    Button::DPadUp,
                    Button::DPadDown,
                ]
                .into_iter()
                .any(|b| p.button(b))
            })
        })
    }
}

/// Abre los mandos que se conectan y suelta los que se van.
fn handle_hotplug(event: &Event, subsystem: &sdl3::GamepadSubsystem, pads: &mut Vec<Gamepad>) {
    match event {
        Event::GamepadAdded { which, .. } => {
            if let Ok(pad) = subsystem.open(*which) {
                pads.push(pad);
            }
        }
        Event::GamepadRemoved { which, .. } => pads.retain(|p| p.id().ok() != Some(*which)),
        _ => {}
    }
}

fn is_direction(nav: Nav) -> bool {
    matches!(nav, Nav::Left | Nav::Right | Nav::Up | Nav::Down)
}
