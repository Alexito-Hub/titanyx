//! Launcher ⇄ runner. Mensajes pequeños con prefijo de longitud (u32 LE) y
//! cuerpo `postcard` sobre un socket local (named pipe en Windows, UDS en Unix).
//! Nunca pasan frames ni audio por aquí: solo control.

pub mod controls;
pub mod shm;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use interprocess::local_socket::{GenericNamespaced, Name, ToNsName};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Variable de entorno que cambia la carpeta de datos (la heredan las partidas).
pub const DATA_DIR_VAR: &str = "TITANYX_DATA_DIR";

/// Tope defensivo: ningún mensaje de control necesita más de 64 KiB.
const MAX_MESSAGE: u32 = 64 * 1024;

/// Lo que el launcher entrega al runner por línea de comandos (JSON).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchSpec {
    pub core_path: PathBuf,
    pub rom_path: PathBuf,
    pub system_dir: PathBuf,
    pub save_dir: PathBuf,
    pub socket_name: String,
    pub fullscreen: bool,
    /// Si es `true` y existe `<juego>.auto.state`, retoma la partida exactamente donde se dejó.
    #[serde(default)]
    pub resume_state: bool,
    /// Si se indica, el runner ejecuta sin ventana propia y escribe frames RGBA8 en esta memoria compartida.
    #[serde(default)]
    pub shm_path: Option<PathBuf>,
    /// Si es `true`, guarda `<juego>.auto.state` al cerrar la partida para «Continuar».
    #[serde(default = "default_true")]
    pub auto_save_on_exit: bool,
    /// Volumen inicial de audio (0..=100).
    #[serde(default = "default_volume")]
    pub volume_pct: u8,
    #[serde(default)]
    pub muted: bool,
    /// Opciones específicas para el núcleo (p. ej. skips de MAME/FBNeo).
    #[serde(default)]
    pub core_options: Vec<(String, String)>,
    /// Botones del mando de cada jugador, ya resueltos para esta consola.
    #[serde(default = "controls::default_gamepad_maps")]
    pub gamepad_maps: Vec<controls::GamepadMap>,
    /// Tipo de mando (`RETRO_DEVICE_*`) que se conecta al puerto de cada
    /// jugador que juega. `None` deja lo que traiga el núcleo.
    #[serde(default)]
    pub port_device: Option<u32>,
    /// Jugadores con teclas asignadas: juegan aunque no tengan mando.
    #[serde(default)]
    pub keyboard_players: [bool; controls::MAX_PLAYERS],
}

fn default_true() -> bool {
    true
}

fn default_volume() -> u8 {
    100
}

/// Rutas de guardado por juego dentro de `save_dir` (`data/saves/<núcleo>/`).
#[derive(Debug, Clone)]
pub struct GameSavePaths {
    /// Memory Card 1 / SRAM / batería del cartucho (`<juego>.srm`).
    pub srm: PathBuf,
    /// Reloj interno del cartucho (`<juego>.rtc`).
    pub rtc: PathBuf,
    /// Instantánea automática guardada al salir (`<juego>.auto.state`).
    pub auto_state: PathBuf,
    dir: PathBuf,
    stem: String,
}

impl GameSavePaths {
    pub fn for_rom(save_dir: &Path, rom_path: &Path) -> Self {
        let stem = sanitize_save_stem(rom_path);
        Self {
            srm: save_dir.join(format!("{stem}.srm")),
            rtc: save_dir.join(format!("{stem}.rtc")),
            auto_state: save_dir.join(format!("{stem}.auto.state")),
            dir: save_dir.to_path_buf(),
            stem,
        }
    }

    pub fn slot(&self, slot: u8) -> PathBuf {
        self.dir.join(format!("{}.state{slot}.bin", self.stem))
    }
}

fn sanitize_save_stem(rom_path: &Path) -> String {
    let raw = rom_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "game".to_owned());
    let clean: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_matches('.');
    if clean.is_empty() {
        "game".to_owned()
    } else {
        clean.to_owned()
    }
}

impl LaunchSpec {
    pub fn to_arg(&self) -> String {
        serde_json::to_string(self).expect("LaunchSpec siempre serializa")
    }

    pub fn from_arg(arg: &str) -> Result<Self, IpcError> {
        serde_json::from_str(arg).map_err(|e| IpcError::Decode(e.to_string()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToRunner {
    Pause,
    Resume,
    Reset,
    SaveState { slot: u8 },
    LoadState { slot: u8 },
    Quit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FromRunner {
    Started { core: String, fps: f64 },
    StateSaved { slot: u8 },
    StateLoaded { slot: u8 },
    Error(String),
    Exited,
}

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("E/S: {0}")]
    Io(#[from] io::Error),
    #[error("mensaje demasiado grande: {0} bytes")]
    TooLarge(u32),
    #[error("no se pudo decodificar: {0}")]
    Decode(String),
}

pub fn socket_name(id: &str) -> io::Result<Name<'static>> {
    format!("titanyx-{id}.sock").to_ns_name::<GenericNamespaced>()
}

pub fn send<T: Serialize>(writer: &mut impl Write, message: &T) -> Result<(), IpcError> {
    let body = postcard::to_stdvec(message).map_err(|e| IpcError::Decode(e.to_string()))?;
    let len = u32::try_from(body.len()).map_err(|_| IpcError::TooLarge(u32::MAX))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

pub fn receive<T: DeserializeOwned>(
    reader: &mut impl Read,
    buffer: &mut Vec<u8>,
) -> Result<T, IpcError> {
    let mut len = [0u8; 4];
    reader.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_MESSAGE {
        return Err(IpcError::TooLarge(len));
    }
    buffer.resize(len as usize, 0);
    reader.read_exact(buffer)?;
    postcard::from_bytes(buffer).map_err(|e| IpcError::Decode(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut wire = Vec::new();
        send(&mut wire, &ToRunner::SaveState { slot: 3 }).unwrap();
        let mut buffer = Vec::new();
        let msg: ToRunner = receive(&mut wire.as_slice(), &mut buffer).unwrap();
        assert!(matches!(msg, ToRunner::SaveState { slot: 3 }));
    }
}
