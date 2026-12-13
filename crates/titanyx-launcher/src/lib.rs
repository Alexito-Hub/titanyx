//! Decide *cómo* se ejecuta cada sistema y gestiona la sesión de juego.
//!
//! Modelo híbrido:
//! - **libretro** (render por software) en `titanyx-runner`: Arcade, NES,
//!   SNES, GBA y PS1.
//! - **standalone** como proceso hijo: PCSX2 (PS2), Dolphin (GameCube/Wii),
//!   RPCS3 (PS3) y shadPS4 (PS4). Son los proyectos de referencia de esos
//!   sistemas y gestionan su propio render por GPU.

pub mod arcade;
pub mod config;
pub mod controllers;
pub mod detect;
pub mod pcsx2;
pub mod rpcs3;
mod session;
pub mod shadps4;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use titanyx_installer::{InstallDirs, Package, core_filename};
pub use config::{EmulatorsConfig, StandaloneConfig};
pub use session::{
    GameSession, LaunchError, LaunchOptions, RunnerLaunch, SessionEvent, launch, launch_runner,
    launch_with_config, launch_with_options,
};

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

    pub fn backend(self) -> Backend {
        use Backend::{Libretro, Standalone};
        match self {
            System::Arcade => Libretro { core: "fbneo" },
            System::Nes => Libretro { core: "mesen" },
            System::Snes => Libretro { core: "snes9x" },
            System::GameBoyAdvance => Libretro { core: "mgba" },
            // pcsx_rearmed trae BIOS HLE: PS1 funciona sin BIOS de Sony.
            System::Ps1 => Libretro { core: "pcsx_rearmed" },
            System::Ps2 => Standalone(Emulator::Pcsx2),
            System::GameCube | System::Wii => Standalone(Emulator::Dolphin),
            System::Ps3 => Standalone(Emulator::Rpcs3),
            System::Ps4 => Standalone(Emulator::ShadPs4),
        }
    }

    /// Lo que Titanyx instala automáticamente para este sistema.
    pub fn package(self) -> Package {
        match self.backend() {
            Backend::Libretro { core } => Package::LibretroCore(core),
            Backend::Standalone(Emulator::Pcsx2) => Package::Pcsx2,
            Backend::Standalone(Emulator::Dolphin) => Package::Dolphin,
            Backend::Standalone(Emulator::Rpcs3) => Package::Rpcs3,
            Backend::Standalone(Emulator::ShadPs4) => Package::ShadPs4,
        }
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
            System::Ps2 => Some("PCSX2 necesita la BIOS de tu PS2: Titanyx te pedirá el archivo la primera vez y guardará una copia."),
            System::Ps3 => Some(
                "Titanyx descarga automáticamente el firmware oficial de PS3 desde Sony. Para juegos digitales (.pkg) de pago aporta tu licencia (.rap).",
            ),
            System::Ps4 => Some("shadPS4 es experimental: muchos juegos aún no funcionan. Los juegos deben estar en carpeta (CUSAxxxxx con eboot.bin y sce_sys/param.sfo)."),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Nombre base del núcleo (`<core>_libretro.<dll|so|dylib>`).
    Libretro { core: &'static str },
    Standalone(Emulator),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Emulator {
    Pcsx2,
    Dolphin,
    Rpcs3,
    ShadPs4,
}


impl Paths {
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
    /// Emuladores instalados por Titanyx (`<emulators>/<nombre>/...`).
    pub emulators_dir: PathBuf,
    pub system_dir: PathBuf,
    pub saves_dir: PathBuf,
}
