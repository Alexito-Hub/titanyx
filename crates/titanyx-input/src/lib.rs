//! SDL3 ya trae la base de datos de mapeos de mandos (Xbox, DualShock,
//! DualSense, Switch Pro, 8BitDo…), así que basta con traducir su modelo
//! "Gamepad" al RetroPad de libretro. Se usa la posición física del botón
//! (South/East/West/North), no la etiqueta, igual que RetroArch.
//!
//! Qué botón físico activa cada botón de la consola lo decide el usuario:
//! llega como un [`GamepadMap`] por jugador.

use sdl3::GamepadSubsystem;
use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3::joystick::JoystickId;
use sdl3::keyboard::{KeyboardState, Scancode};
use titanyx_ipc::controls::{GamepadMap, MAX_PLAYERS, PadInput, PadTarget};
use titanyx_libretro::ffi::*;

pub const MAX_PORTS: usize = MAX_PLAYERS;

/// Estado de un puerto: botones, ejes y gatillos. Copiable y sin heap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PortState {
    /// Bit `n` = `RETRO_DEVICE_ID_JOYPAD_*` con valor `n`.
    pub buttons: u16,
    /// `[stick][x|y]`, stick 0 = izquierdo, 1 = derecho.
    pub analog: [[i16; 2]; 2],
    /// Presión de L2 y R2 (GameCube y PS2 distinguen cuánto se aprietan).
    pub triggers: [i16; 2],
}

impl PortState {
    /// Respuesta directa a `retro_input_state`.
    pub fn query(&self, device: u32, index: u32, id: u32) -> i16 {
        match device {
            RETRO_DEVICE_JOYPAD if id == RETRO_DEVICE_ID_JOYPAD_MASK => self.buttons as i16,
            RETRO_DEVICE_JOYPAD if id < 16 => i16::from(self.buttons & (1 << id) != 0),
            RETRO_DEVICE_ANALOG if index < 2 && id < 2 => self.analog[index as usize][id as usize],
            RETRO_DEVICE_ANALOG if index == RETRO_DEVICE_INDEX_ANALOG_BUTTON => match id {
                RETRO_DEVICE_ID_JOYPAD_L2 => self.triggers[0],
                RETRO_DEVICE_ID_JOYPAD_R2 => self.triggers[1],
                // El resto de botones no mide la presión: a fondo o nada.
                0..16 if self.buttons & (1 << id) != 0 => i16::MAX,
                _ => 0,
            },
            _ => 0,
        }
    }
}

/// Intensidad (0..=`i16::MAX`) de cada botón de la consola en un puerto.
/// Mando y teclado se suman aquí antes de formar el [`PortState`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PortLevels {
    levels: [i16; PadTarget::COUNT],
    /// Botones pulsados, como máscara de `PadTarget`.
    pressed: u32,
}

impl PortLevels {
    /// `level` es la intensidad del control físico. Un gatillo o un stick que
    /// hace de botón solo cuenta a partir de su umbral.
    fn press(&mut self, target: PadTarget, input: PadInput, level: i16) {
        let slot = &mut self.levels[target as usize];
        *slot = (*slot).max(level);
        if level > digital_threshold(input) {
            self.pressed |= target.bit();
        }
    }

    /// Teclas pulsadas, como máscara de `PadTarget`: siempre a tope.
    pub fn press_mask(&mut self, mask: u32) {
        for target in PadTarget::ALL {
            if mask & target.bit() != 0 {
                self.levels[target as usize] = i16::MAX;
            }
        }
        self.pressed |= mask;
    }

    pub fn port_state(&self) -> PortState {
        use PadTarget as T;
        let level = |target: T| self.levels[target as usize];
        // Direcciones opuestas a la vez (posible con teclado) se anulan.
        let axis = |negative, positive| level(positive) - level(negative);
        PortState {
            // Los 16 primeros destinos son los botones del RetroPad.
            buttons: self.pressed as u16,
            triggers: [level(T::L2), level(T::R2)],
            analog: [
                [
                    axis(T::LeftStickLeft, T::LeftStickRight),
                    axis(T::LeftStickUp, T::LeftStickDown),
                ],
                [
                    axis(T::RightStickLeft, T::RightStickRight),
                    axis(T::RightStickUp, T::RightStickDown),
                ],
            ],
        }
    }
}

/// Teclado del modo ventana (`run-testcore.ps1`), con teclas fijas. En la app
/// el teclado lo lee la interfaz con las asignaciones del usuario y llega por
/// memoria compartida.
const KEYBOARD_MAP: [(Scancode, PadTarget); 12] = [
    (Scancode::Up, PadTarget::Up),
    (Scancode::Down, PadTarget::Down),
    (Scancode::Left, PadTarget::Left),
    (Scancode::Right, PadTarget::Right),
    (Scancode::Z, PadTarget::B),
    (Scancode::X, PadTarget::A),
    (Scancode::A, PadTarget::Y),
    (Scancode::S, PadTarget::X),
    (Scancode::Q, PadTarget::L),
    (Scancode::W, PadTarget::R),
    (Scancode::Return, PadTarget::Start),
    (Scancode::RShift, PadTarget::Select),
];

/// Máscara de `PadTarget` a partir del teclado de la ventana SDL.
pub fn window_keyboard_mask(keyboard: &KeyboardState) -> u32 {
    KEYBOARD_MAP
        .iter()
        .filter(|(key, _)| keyboard.is_scancode_pressed(*key))
        .fold(0, |mask, (_, target)| mask | target.bit())
}

/// A partir de qué intensidad un control cuenta como pulsado: los gatillos
/// responden pronto; los sticks, a medio recorrido para no activarse solos.
fn digital_threshold(input: PadInput) -> i16 {
    match input {
        PadInput::LeftTrigger | PadInput::RightTrigger => i16::MAX / 3,
        _ => i16::MAX / 2,
    }
}

/// Intensidad actual (0..=`i16::MAX`) de un control físico del mando.
pub fn input_level(pad: &Gamepad, input: PadInput) -> i16 {
    use PadInput as I;
    let button = |b| if pad.button(b) { i16::MAX } else { 0 };
    let positive = |a| pad.axis(a).max(0);
    // `saturating_neg`: el extremo negativo es -32768 y no tiene opuesto en i16.
    let negative = |a| pad.axis(a).min(0).saturating_neg();
    match input {
        I::South => button(Button::South),
        I::East => button(Button::East),
        I::West => button(Button::West),
        I::North => button(Button::North),
        I::Back => button(Button::Back),
        I::Start => button(Button::Start),
        I::Guide => button(Button::Guide),
        I::DpadUp => button(Button::DPadUp),
        I::DpadDown => button(Button::DPadDown),
        I::DpadLeft => button(Button::DPadLeft),
        I::DpadRight => button(Button::DPadRight),
        I::LeftShoulder => button(Button::LeftShoulder),
        I::RightShoulder => button(Button::RightShoulder),
        I::LeftTrigger => positive(Axis::TriggerLeft),
        I::RightTrigger => positive(Axis::TriggerRight),
        I::LeftStick => button(Button::LeftStick),
        I::RightStick => button(Button::RightStick),
        I::LeftStickUp => negative(Axis::LeftY),
        I::LeftStickDown => positive(Axis::LeftY),
        I::LeftStickLeft => negative(Axis::LeftX),
        I::LeftStickRight => positive(Axis::LeftX),
        I::RightStickUp => negative(Axis::RightY),
        I::RightStickDown => positive(Axis::RightY),
        I::RightStickLeft => negative(Axis::RightX),
        I::RightStickRight => positive(Axis::RightX),
        I::LeftPaddle1 => button(Button::LeftPaddle1),
        I::LeftPaddle2 => button(Button::LeftPaddle2),
        I::RightPaddle1 => button(Button::RightPaddle1),
        I::RightPaddle2 => button(Button::RightPaddle2),
        I::Touchpad => button(Button::Touchpad),
        I::Misc1 => button(Button::Misc1),
    }
}

/// Primer control que el usuario está pulsando con claridad (para elegir un
/// botón en Ajustes). Exige más recorrido que al jugar: así un stick con
/// holgura no se cuela.
pub fn pressed_input(pad: &Gamepad) -> Option<PadInput> {
    PadInput::ALL
        .into_iter()
        .find(|&input| input_level(pad, input) > i16::MAX / 10 * 7)
}

pub struct Gamepads {
    subsystem: GamepadSubsystem,
    slots: [Option<Gamepad>; MAX_PORTS],
    maps: Vec<GamepadMap>,
    /// Última vibración enviada a cada mando.
    rumble: [Rumble; MAX_PORTS],
}

/// `[motor grande, motor pequeño]`, de 0 a 65535.
pub type Rumble = [u16; 2];

/// SDL para la vibración al cabo de este tiempo si no se renueva: si la partida
/// se cierra de golpe, el mando no se queda vibrando.
const RUMBLE_MS: u32 = 500;

impl std::fmt::Debug for Gamepads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let connected = self.slots.iter().filter(|s| s.is_some()).count();
        f.debug_struct("Gamepads")
            .field("connected", &connected)
            .finish()
    }
}

impl Gamepads {
    /// `maps[n]` son los botones del jugador `n + 1`.
    pub fn new(subsystem: GamepadSubsystem, maps: Vec<GamepadMap>) -> Self {
        Self {
            subsystem,
            slots: Default::default(),
            maps,
            rumble: Default::default(),
        }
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
            Err(error) => {
                tracing::info!(%error, "mando aún no disponible; SDL lo volverá a anunciar")
            }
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

    /// Aplica la vibración que pide el juego. Se llama en cada frame.
    pub fn set_rumble(&mut self, rumble: [Rumble; MAX_PORTS]) {
        for ((slot, last), wanted) in self.slots.iter_mut().zip(&mut self.rumble).zip(rumble) {
            // Mientras vibra se renueva; parado solo se avisa una vez.
            if (wanted != *last || wanted != [0, 0])
                && let Some(pad) = slot
            {
                // Los mandos sin motores devuelven error: no hay nada que hacer.
                let _ = pad.set_rumble(wanted[0], wanted[1], RUMBLE_MS);
            }
            *last = wanted;
        }
    }

    pub fn is_connected(&self, port: usize) -> bool {
        self.slots.get(port).is_some_and(Option::is_some)
    }

    /// Lee los mandos (SDL los actualiza al bombear eventos) y les suma el
    /// teclado de cada jugador.
    pub fn snapshot(&self, keyboard: [u32; MAX_PORTS]) -> [PortState; MAX_PORTS] {
        std::array::from_fn(|port| {
            let mut levels = PortLevels::default();
            if let (Some(pad), Some(map)) = (&self.slots[port], self.maps.get(port)) {
                for &(target, input) in map {
                    levels.press(target, input, input_level(pad, input));
                }
            }
            levels.press_mask(keyboard[port]);
            levels.port_state()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmask_and_single_button_agree() {
        let state = PortState {
            buttons: 1 << RETRO_DEVICE_ID_JOYPAD_START,
            ..Default::default()
        };
        assert_eq!(
            state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_START),
            1
        );
        assert_eq!(
            state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_A),
            0
        );
        assert_eq!(
            state.query(RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_MASK),
            1 << 3
        );
    }

    /// Los valores de `PadTarget` son contrato con libretro: si cambian, los
    /// botones llegarían cruzados al juego.
    #[test]
    fn targets_match_the_libretro_ids() {
        for (target, id) in [
            (PadTarget::B, RETRO_DEVICE_ID_JOYPAD_B),
            (PadTarget::Y, RETRO_DEVICE_ID_JOYPAD_Y),
            (PadTarget::Select, RETRO_DEVICE_ID_JOYPAD_SELECT),
            (PadTarget::Start, RETRO_DEVICE_ID_JOYPAD_START),
            (PadTarget::Up, RETRO_DEVICE_ID_JOYPAD_UP),
            (PadTarget::Down, RETRO_DEVICE_ID_JOYPAD_DOWN),
            (PadTarget::Left, RETRO_DEVICE_ID_JOYPAD_LEFT),
            (PadTarget::Right, RETRO_DEVICE_ID_JOYPAD_RIGHT),
            (PadTarget::A, RETRO_DEVICE_ID_JOYPAD_A),
            (PadTarget::X, RETRO_DEVICE_ID_JOYPAD_X),
            (PadTarget::L, RETRO_DEVICE_ID_JOYPAD_L),
            (PadTarget::R, RETRO_DEVICE_ID_JOYPAD_R),
            (PadTarget::L2, RETRO_DEVICE_ID_JOYPAD_L2),
            (PadTarget::R2, RETRO_DEVICE_ID_JOYPAD_R2),
            (PadTarget::L3, RETRO_DEVICE_ID_JOYPAD_L3),
            (PadTarget::R3, RETRO_DEVICE_ID_JOYPAD_R3),
        ] {
            assert_eq!(target as u32, id, "{target:?}");
        }
    }

    #[test]
    fn stick_can_drive_the_dpad_and_triggers_act_as_buttons() {
        let mut levels = PortLevels::default();
        levels.press(PadTarget::Up, PadInput::LeftStickUp, 10_000); // holgura: no cuenta
        levels.press(PadTarget::Right, PadInput::LeftStickRight, 25_000);
        levels.press(PadTarget::L2, PadInput::LeftTrigger, 12_000);
        let state = levels.port_state();
        assert_eq!(
            state.buttons,
            (PadTarget::Right.bit() | PadTarget::L2.bit()) as u16
        );
        // Además de pulsado, se sabe cuánto.
        let pressure = |id| state.query(RETRO_DEVICE_ANALOG, RETRO_DEVICE_INDEX_ANALOG_BUTTON, id);
        assert_eq!(pressure(RETRO_DEVICE_ID_JOYPAD_L2), 12_000);
        assert_eq!(pressure(RETRO_DEVICE_ID_JOYPAD_RIGHT), i16::MAX);
        assert_eq!(pressure(RETRO_DEVICE_ID_JOYPAD_A), 0);
    }

    #[test]
    fn sticks_keep_their_intensity_and_keys_push_them_fully() {
        let mut levels = PortLevels::default();
        levels.press(PadTarget::LeftStickLeft, PadInput::LeftStickLeft, 9_000);
        assert_eq!(levels.port_state().analog[0], [-9_000, 0]);

        levels.press_mask(PadTarget::RightStickDown.bit() | PadTarget::A.bit());
        let state = levels.port_state();
        assert_eq!(state.analog[1], [0, i16::MAX]);
        assert_eq!(state.buttons, PadTarget::A.bit() as u16);
    }

    #[test]
    fn opposite_directions_cancel_out() {
        let mut levels = PortLevels::default();
        levels.press_mask(PadTarget::LeftStickUp.bit() | PadTarget::LeftStickDown.bit());
        assert_eq!(levels.port_state().analog[0], [0, 0]);
    }
}
