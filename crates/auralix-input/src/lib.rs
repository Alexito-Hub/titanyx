//! SDL3 ya trae la base de datos de mapeos de mandos (Xbox, DualShock,
//! DualSense, Switch Pro, 8BitDo…), así que basta con traducir su modelo
//! "Gamepad" al RetroPad de libretro. Se usa la posición física del botón
//! (South/East/West/North), no la etiqueta, igual que RetroArch.

use auralix_libretro::ffi::*;
use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3::joystick::JoystickId;
use sdl3::keyboard::{KeyboardState, Scancode};
use sdl3::GamepadSubsystem;

pub const MAX_PORTS: usize = 4;

/// Estado de un puerto: 2 bytes de botones + 4 ejes. Copiable y sin heap.
#[derive(Debug, Clone, Copy, Default)]
pub struct PortState {
    /// Bit `n` = `RETRO_DEVICE_ID_JOYPAD_*` con valor `n`.
    pub buttons: u16,
    /// `[stick][x|y]`, stick 0 = izquierdo, 1 = derecho.
    pub analog: [[i16; 2]; 2],
}

impl PortState {
    /// Respuesta directa a `retro_input_state`.
    pub fn query(&self, device: u32, index: u32, id: u32) -> i16 {
        match device {
            RETRO_DEVICE_JOYPAD if id == RETRO_DEVICE_ID_JOYPAD_MASK => self.buttons as i16,
            RETRO_DEVICE_JOYPAD if id < 16 => i16::from(self.buttons & (1 << id) != 0),
            RETRO_DEVICE_ANALOG if index < 2 && id < 2 => self.analog[index as usize][id as usize],
            _ => 0,
        }
    }
}

const BUTTON_MAP: [(Button, u32); 14] = [
    (Button::South, RETRO_DEVICE_ID_JOYPAD_B),
    (Button::East, RETRO_DEVICE_ID_JOYPAD_A),
    (Button::West, RETRO_DEVICE_ID_JOYPAD_Y),
    (Button::North, RETRO_DEVICE_ID_JOYPAD_X),
    (Button::Back, RETRO_DEVICE_ID_JOYPAD_SELECT),
    (Button::Start, RETRO_DEVICE_ID_JOYPAD_START),
    (Button::DPadUp, RETRO_DEVICE_ID_JOYPAD_UP),
    (Button::DPadDown, RETRO_DEVICE_ID_JOYPAD_DOWN),
    (Button::DPadLeft, RETRO_DEVICE_ID_JOYPAD_LEFT),
    (Button::DPadRight, RETRO_DEVICE_ID_JOYPAD_RIGHT),
    (Button::LeftShoulder, RETRO_DEVICE_ID_JOYPAD_L),
    (Button::RightShoulder, RETRO_DEVICE_ID_JOYPAD_R),
    (Button::LeftStick, RETRO_DEVICE_ID_JOYPAD_L3),
    (Button::RightStick, RETRO_DEVICE_ID_JOYPAD_R3),
];

/// Teclado como mando del puerto 0 (para probar sin mando físico).
/// Distribución habitual de los frontends: Z/X = B/A, A/S = Y/X.
const KEYBOARD_MAP: [(Scancode, u32); 12] = [
    (Scancode::Up, RETRO_DEVICE_ID_JOYPAD_UP),
    (Scancode::Down, RETRO_DEVICE_ID_JOYPAD_DOWN),
    (Scancode::Left, RETRO_DEVICE_ID_JOYPAD_LEFT),
    (Scancode::Right, RETRO_DEVICE_ID_JOYPAD_RIGHT),
    (Scancode::Z, RETRO_DEVICE_ID_JOYPAD_B),
    (Scancode::X, RETRO_DEVICE_ID_JOYPAD_A),
    (Scancode::A, RETRO_DEVICE_ID_JOYPAD_Y),
    (Scancode::S, RETRO_DEVICE_ID_JOYPAD_X),
    (Scancode::Q, RETRO_DEVICE_ID_JOYPAD_L),
    (Scancode::W, RETRO_DEVICE_ID_JOYPAD_R),
    (Scancode::Return, RETRO_DEVICE_ID_JOYPAD_START),
    (Scancode::RShift, RETRO_DEVICE_ID_JOYPAD_SELECT),
];

/// Bitmask RetroPad a partir del teclado; se combina (OR) con el puerto 0.
pub fn keyboard_buttons(keyboard: &KeyboardState) -> u16 {
    KEYBOARD_MAP
        .iter()
        .filter(|(key, _)| keyboard.is_scancode_pressed(*key))
        .fold(0, |acc, (_, id)| acc | (1 << id))
}

/// Umbral para convertir gatillos analógicos en L2/R2 digitales.
const TRIGGER_THRESHOLD: i16 = i16::MAX / 3;

pub struct Gamepads {
    subsystem: GamepadSubsystem,
    slots: [Option<Gamepad>; MAX_PORTS],
}

impl std::fmt::Debug for Gamepads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let connected = self.slots.iter().filter(|s| s.is_some()).count();
        f.debug_struct("Gamepads").field("connected", &connected).finish()
    }
}

impl Gamepads {
    pub fn new(subsystem: GamepadSubsystem) -> Self {
        Self { subsystem, slots: Default::default() }
    }

    /// Llamar con `Event::GamepadAdded { which, .. }`.
    pub fn on_added(&mut self, id: JoystickId) {
        let Some(free) = self.slots.iter().position(Option::is_none) else {
            tracing::warn!("más de {MAX_PORTS} mandos: ignorado");
            return;
        };
        match self.subsystem.open(id) {
            Ok(pad) => {
                tracing::info!(port = free, name = ?pad.name(), "mando conectado");
                self.slots[free] = Some(pad);
            }
            // Normal con DualSense/DualShock 4: SDL anuncia primero el
            // dispositivo genérico y, al pasar al driver HIDAPI, lo retira y
            // anuncia el definitivo, que sí se abre. No es un fallo real.
            Err(error) => tracing::info!(%error, "mando aún no disponible; SDL lo volverá a anunciar"),
        }
    }

    /// Llamar con `Event::GamepadRemoved { which, .. }`. El puerto queda libre
    /// pero los demás no se reordenan (el jugador 2 sigue siendo el 2).
    pub fn on_removed(&mut self, id: JoystickId) {
        for slot in &mut self.slots {
            if slot.as_ref().and_then(|p| p.id().ok()) == Some(id) {
                *slot = None;
            }
        }
    }

    /// Lee el estado actual (SDL lo actualiza al bombear eventos).
    pub fn snapshot(&self, out: &mut [PortState; MAX_PORTS]) {
        for (slot, state) in self.slots.iter().zip(out.iter_mut()) {
            *state = slot.as_ref().map_or_else(PortState::default, read_pad);
        }
    }
}

fn read_pad(pad: &Gamepad) -> PortState {
    let mut buttons = BUTTON_MAP
        .iter()
        .filter(|(button, _)| pad.button(*button))
        .fold(0u16, |acc, (_, id)| acc | (1 << id));
    if pad.axis(Axis::TriggerLeft) > TRIGGER_THRESHOLD {
        buttons |= 1 << RETRO_DEVICE_ID_JOYPAD_L2;
    }
    if pad.axis(Axis::TriggerRight) > TRIGGER_THRESHOLD {
        buttons |= 1 << RETRO_DEVICE_ID_JOYPAD_R2;
    }
    PortState {
        buttons,
        analog: [
            [pad.axis(Axis::LeftX), pad.axis(Axis::LeftY)],
            [pad.axis(Axis::RightX), pad.axis(Axis::RightY)],
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmask_and_single_button_agree() {
        let state = PortState { buttons: 1 << RETRO_DEVICE_ID_JOYPAD_START, ..Default::default() };
        assert_eq!(state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_START), 1);
        assert_eq!(state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A), 0);
        assert_eq!(state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_MASK), 1 << 3);
    }
}
