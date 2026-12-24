//! Vocabulario común de los controles: qué botones tiene la consola
//! ([`PadTarget`]) y qué se puede pulsar en un mando físico ([`PadInput`]).
//!
//! El launcher decide las asignaciones y el runner las aplica en cada frame;
//! aquí no hay nada de SDL ni de egui para que ambos lados puedan usarlo.

use serde::{Deserialize, Serialize};

/// Jugadores con controles propios (puertos del runner).
pub const MAX_PLAYERS: usize = 4;

/// Botón o dirección de stick de la consola emulada.
///
/// Los 16 primeros coinciden con `RETRO_DEVICE_ID_JOYPAD_*` de libretro, así
/// que `bit()` sirve directamente como máscara RetroPad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[repr(u8)]
pub enum PadTarget {
    B = 0,
    Y = 1,
    Select = 2,
    Start = 3,
    Up = 4,
    Down = 5,
    Left = 6,
    Right = 7,
    A = 8,
    X = 9,
    L = 10,
    R = 11,
    L2 = 12,
    R2 = 13,
    L3 = 14,
    R3 = 15,
    LeftStickUp = 16,
    LeftStickDown = 17,
    LeftStickLeft = 18,
    LeftStickRight = 19,
    RightStickUp = 20,
    RightStickDown = 21,
    RightStickLeft = 22,
    RightStickRight = 23,
}

impl PadTarget {
    pub const COUNT: usize = 24;

    pub const ALL: [Self; Self::COUNT] = [
        Self::B,
        Self::Y,
        Self::Select,
        Self::Start,
        Self::Up,
        Self::Down,
        Self::Left,
        Self::Right,
        Self::A,
        Self::X,
        Self::L,
        Self::R,
        Self::L2,
        Self::R2,
        Self::L3,
        Self::R3,
        Self::LeftStickUp,
        Self::LeftStickDown,
        Self::LeftStickLeft,
        Self::LeftStickRight,
        Self::RightStickUp,
        Self::RightStickDown,
        Self::RightStickLeft,
        Self::RightStickRight,
    ];

    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Lo que se puede pulsar o mover en un mando físico. Se usa la posición del
/// botón (`South` = A de Xbox = Cruz de PlayStation), no su etiqueta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadInput {
    South,
    East,
    West,
    North,
    Back,
    Start,
    Guide,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    LeftStick,
    RightStick,
    LeftStickUp,
    LeftStickDown,
    LeftStickLeft,
    LeftStickRight,
    RightStickUp,
    RightStickDown,
    RightStickLeft,
    RightStickRight,
    LeftPaddle1,
    LeftPaddle2,
    RightPaddle1,
    RightPaddle2,
    Touchpad,
    Misc1,
}

impl PadInput {
    pub const ALL: [Self; 31] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::Back,
        Self::Start,
        Self::Guide,
        Self::DpadUp,
        Self::DpadDown,
        Self::DpadLeft,
        Self::DpadRight,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::LeftStick,
        Self::RightStick,
        Self::LeftStickUp,
        Self::LeftStickDown,
        Self::LeftStickLeft,
        Self::LeftStickRight,
        Self::RightStickUp,
        Self::RightStickDown,
        Self::RightStickLeft,
        Self::RightStickRight,
        Self::LeftPaddle1,
        Self::LeftPaddle2,
        Self::RightPaddle1,
        Self::RightPaddle2,
        Self::Touchpad,
        Self::Misc1,
    ];
}

/// Asignaciones del mando de un jugador. Un destino puede repetirse (varios
/// botones físicos para la misma acción) o faltar (sin asignar).
pub type GamepadMap = Vec<(PadTarget, PadInput)>;

/// Mando de serie: cada botón físico hace lo mismo que el del RetroPad.
pub fn default_gamepad_map() -> GamepadMap {
    use PadInput as I;
    use PadTarget as T;
    vec![
        (T::B, I::South),
        (T::A, I::East),
        (T::Y, I::West),
        (T::X, I::North),
        (T::Select, I::Back),
        (T::Start, I::Start),
        (T::Up, I::DpadUp),
        (T::Down, I::DpadDown),
        (T::Left, I::DpadLeft),
        (T::Right, I::DpadRight),
        (T::L, I::LeftShoulder),
        (T::R, I::RightShoulder),
        (T::L2, I::LeftTrigger),
        (T::R2, I::RightTrigger),
        (T::L3, I::LeftStick),
        (T::R3, I::RightStick),
        (T::LeftStickUp, I::LeftStickUp),
        (T::LeftStickDown, I::LeftStickDown),
        (T::LeftStickLeft, I::LeftStickLeft),
        (T::LeftStickRight, I::LeftStickRight),
        (T::RightStickUp, I::RightStickUp),
        (T::RightStickDown, I::RightStickDown),
        (T::RightStickLeft, I::RightStickLeft),
        (T::RightStickRight, I::RightStickRight),
    ]
}

/// Los cuatro jugadores con el mando de serie.
pub fn default_gamepad_maps() -> Vec<GamepadMap> {
    vec![default_gamepad_map(); MAX_PLAYERS]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_consecutive_bits() {
        for (index, target) in PadTarget::ALL.into_iter().enumerate() {
            assert_eq!(target as usize, index);
            assert_eq!(target.bit(), 1 << index);
        }
    }

    #[test]
    fn default_map_covers_every_target_once() {
        let map = default_gamepad_map();
        for target in PadTarget::ALL {
            assert_eq!(
                map.iter().filter(|(t, _)| *t == target).count(),
                1,
                "{target:?}"
            );
        }
    }
}
