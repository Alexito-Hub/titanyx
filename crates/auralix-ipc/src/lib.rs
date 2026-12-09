//! Launcher ⇄ runner. Mensajes pequeños con prefijo de longitud (u32 LE) y
//! cuerpo `postcard` sobre un socket local (named pipe en Windows, UDS en Unix).
//! Nunca pasan frames ni audio por aquí: solo control.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use interprocess::local_socket::{GenericNamespaced, Name, ToNsName};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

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
    format!("auralix-{id}.sock").to_ns_name::<GenericNamespaced>()
}

pub fn send<T: Serialize>(writer: &mut impl Write, message: &T) -> Result<(), IpcError> {
    let body = postcard::to_stdvec(message).map_err(|e| IpcError::Decode(e.to_string()))?;
    let len = u32::try_from(body.len()).map_err(|_| IpcError::TooLarge(u32::MAX))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

pub fn receive<T: DeserializeOwned>(reader: &mut impl Read, buffer: &mut Vec<u8>) -> Result<T, IpcError> {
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
