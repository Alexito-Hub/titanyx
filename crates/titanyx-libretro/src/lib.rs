//! Host de núcleos libretro.
//!
//! Restricciones del API de libretro que moldean este crate:
//! - Los callbacks C no llevan puntero de contexto: el estado vive en un
//!   `thread_local!` y [`Core`] es `!Send` para no salir de ese hilo.
//! - Casi todos los núcleos usan variables globales: **un núcleo por proceso**.
//!   Por eso la emulación corre en `titanyx-runner`, un proceso aparte que se
//!   destruye al cerrar el juego (y devuelve el 100 % de su RAM al sistema,
//!   cosa que `dlclose` no garantiza).

mod callbacks;
mod core;
pub mod ffi;
mod log;

pub use callbacks::{Frontend, InputSource, PixelFormat, VideoFrame};
pub use core::{Core, CoreDirs, CoreError, CoreInfo};
pub use log::recent_core_logs;
