//! Qué núcleo libretro ejecuta cada sistema y cómo se lanza una partida.
//!
//! Todas las consolas corren en `titanyx-runner`, un proceso por partida, sin
//! ventanas ajenas: los núcleos dibujan por CPU o por OpenGL y la imagen llega
//! a la interfaz por memoria compartida.

pub mod arcade;
pub mod detect;
pub mod options;
pub mod ps2;
pub mod ps3;
pub mod ps4;
mod session;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use session::{
    GameSession, LaunchError, LaunchOptions, RunnerLaunch, SessionEvent, launch, launch_runner,
};
pub use titanyx_installer::{InstallDirs, Package, core_filename};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum System {
    Arcade,
    Nes,
    Snes,
    GameBoyAdvance,
    Ps1,
    Ps2,
    GameCube,
    Wii,
    Ps3,
    Ps4,
}

impl System {
    pub const ALL: [System; 10] = [
        System::Arcade,
        System::Nes,
        System::Snes,
        System::GameBoyAdvance,
        System::Ps1,
        System::Ps2,
        System::GameCube,
        System::Wii,
        System::Ps3,
        System::Ps4,
    ];

    /// Nombre base del núcleo (`<core>_libretro.<dll|so|dylib>`).
    pub fn core(self) -> &'static str {
        match self {
            System::Arcade => "fbneo",
            System::Nes => "mesen",
            System::Snes => "snes9x",
            System::GameBoyAdvance => "mgba",
            // pcsx_rearmed trae BIOS HLE: PS1 funciona sin BIOS de Sony.
            System::Ps1 => "pcsx_rearmed",
            System::Ps2 => "pcsx2",
            System::GameCube | System::Wii => "dolphin",
            System::Ps3 => "rpcs3",
            System::Ps4 => "shadps4",
        }
    }

    /// Los núcleos 3D guardan BIOS, tarjetas de memoria y juegos instalados en
    /// una carpeta propia dentro de `emulators/`; el resto usa `system/`.
    fn uses_emulators_dir(self) -> bool {
        matches!(
            self,
            System::Ps2 | System::GameCube | System::Wii | System::Ps3 | System::Ps4
        )
    }

    /// ¿Se puede guardar y retomar la partida en cualquier punto?
    pub fn has_save_states(self) -> bool {
        !matches!(self, System::Ps3 | System::Ps4)
    }

    /// Mando que hay que conectar a la consola (`RETRO_DEVICE_*`). `None` = el
    /// que traiga el núcleo.
    pub fn port_device(self) -> Option<u32> {
        const JOYPAD: u32 = 1;
        match self {
            // `pcsx_rearmed` arranca con el mando digital original, sin
            // sticks: se le pide un DualShock (subclase 1 de `ANALOG`).
            System::Ps1 => Some((2 << 8) | 5),
            // Dolphin no conecta ningún mando si no se le dice.
            System::GameCube => Some(JOYPAD),
            System::Wii => Some(WiiController::default().device()),
            _ => None,
        }
    }

    /// Lo que Titanyx instala automáticamente para este sistema.
    pub fn package(self) -> Package {
        Package::LibretroCore(self.core())
    }

    /// Paquetes adicionales útiles que se descargan en segundo plano (motores Arcade extra, DATs, firmware PS3).
    pub fn extra_packages(self) -> &'static [Package] {
        match self {
            System::Arcade => &[
                Package::LibretroCore("mame2003_plus"),
                Package::LibretroCore("mame"),
                Package::ArcadeDats,
            ],
            System::Ps3 => &[Package::Ps3Firmware],
            _ => &[],
        }
    }

    /// Lo que el usuario debe aportar y Titanyx no puede (ni debe) descargar.
    pub fn user_requirement(self) -> Option<&'static str> {
        match self {
            System::Ps2 => Some(
                "PS2 necesita la BIOS de tu consola: Titanyx te pedirá el archivo la primera vez y guardará una copia.",
            ),
            System::Ps3 => Some(
                "Titanyx descarga automáticamente el firmware oficial de PS3 desde Sony. Para juegos digitales (.pkg) de pago aporta tu licencia (.rap).",
            ),
            System::Ps4 => Some(
                "PS4 es experimental: muchos juegos aún no funcionan. Los juegos deben estar en carpeta (CUSAxxxxx con eboot.bin y sce_sys/param.sfo).",
            ),
            _ => None,
        }
    }

    /// Identificador estable que se guarda en el catálogo.
    pub fn id(self) -> &'static str {
        match self {
            System::Arcade => "arcade",
            System::Nes => "nes",
            System::Snes => "snes",
            System::GameBoyAdvance => "gba",
            System::Ps1 => "ps1",
            System::Ps2 => "ps2",
            System::GameCube => "gamecube",
            System::Wii => "wii",
            System::Ps3 => "ps3",
            System::Ps4 => "ps4",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Nombre para la interfaz.
    pub fn label(self) -> &'static str {
        match self {
            System::Arcade => "Arcade",
            System::Nes => "NES",
            System::Snes => "SNES",
            System::GameBoyAdvance => "GBA",
            System::Ps1 => "PS1",
            System::Ps2 => "PS2",
            System::GameCube => "GameCube",
            System::Wii => "Wii",
            System::Ps3 => "PS3",
            System::Ps4 => "PS4",
        }
    }

    /// Carpeta del sistema en libretro-thumbnails (carátulas).
    pub fn thumbnails_db(self) -> &'static str {
        match self {
            System::Arcade => "FBNeo - Arcade Games",
            System::Nes => "Nintendo - Nintendo Entertainment System",
            System::Snes => "Nintendo - Super Nintendo Entertainment System",
            System::GameBoyAdvance => "Nintendo - Game Boy Advance",
            System::Ps1 => "Sony - PlayStation",
            System::Ps2 => "Sony - PlayStation 2",
            System::GameCube => "Nintendo - GameCube",
            System::Wii => "Nintendo - Wii",
            System::Ps3 => "Sony - PlayStation 3",
            System::Ps4 => "Sony - PlayStation 4",
        }
    }
}

/// Mando que se conecta a la Wii: cada juego pide uno distinto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WiiController {
    #[default]
    Nunchuk,
    Sideways,
    Upright,
    Classic,
    GameCube,
}

impl WiiController {
    pub const ALL: [Self; 5] = [
        Self::Nunchuk,
        Self::Sideways,
        Self::Upright,
        Self::Classic,
        Self::GameCube,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Nunchuk => "Mando + Nunchuk",
            Self::Sideways => "Mando horizontal",
            Self::Upright => "Mando vertical",
            Self::Classic => "Mando clásico",
            Self::GameCube => "Mando de GameCube",
        }
    }

    /// Subclases de `RETRO_DEVICE_JOYPAD` que define el núcleo de Dolphin.
    pub fn device(self) -> u32 {
        const JOYPAD: u32 = 1;
        match self {
            Self::Upright => JOYPAD,
            Self::Sideways => (2 << 8) | JOYPAD,
            Self::Nunchuk => (3 << 8) | JOYPAD,
            Self::Classic => (4 << 8) | JOYPAD,
            Self::GameCube => (6 << 8) | JOYPAD,
        }
    }
}

impl Paths {
    /// Carpeta «system» que recibe el núcleo.
    pub fn core_system_dir(&self, system: System) -> &std::path::Path {
        if system.uses_emulators_dir() {
            &self.emulators_dir
        } else {
            &self.system_dir
        }
    }

    pub fn install_dirs(&self) -> InstallDirs {
        InstallDirs {
            cores: self.cores_dir.clone(),
            emulators: self.emulators_dir.clone(),
            system: self.system_dir.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Paths {
    pub runner_exe: PathBuf,
    pub cores_dir: PathBuf,
    /// Datos de las consolas 3D (`<emulators>/pcsx2`, `dolphin-emu`, `rpcs3`…).
    pub emulators_dir: PathBuf,
    pub system_dir: PathBuf,
    pub saves_dir: PathBuf,
}
