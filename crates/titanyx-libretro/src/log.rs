//! Registros del núcleo (`RETRO_ENVIRONMENT_GET_LOG_INTERFACE`).
//!
//! El formateo lo hace `log_shim.c`; aquí llega el texto final, desde
//! cualquier hilo del núcleo. Se reenvía a `tracing` (objetivo `nucleo`) y se
//! guardan las últimas líneas para poder mostrarlas cuando algo falla.

use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_int};
use std::sync::{Mutex, Once};

use crate::ffi;

/// Últimas líneas del núcleo que se conservan en memoria.
const RECENT_LINES: usize = 64;

static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static INSTALL: Once = Once::new();

unsafe extern "C" {
    fn titanyx_set_log_sink(sink: unsafe extern "C" fn(c_int, *const c_char));
    fn titanyx_log_printf(level: c_int, fmt: *const c_char, ...);
}

/// Función que se entrega al núcleo.
pub(crate) fn printf_for_core() -> ffi::retro_log_printf_t {
    INSTALL.call_once(|| {
        // SAFETY: registra un receptor `extern "C"` válido para toda la vida del proceso.
        unsafe { titanyx_set_log_sink(sink) };
    });
    titanyx_log_printf
}

unsafe extern "C" fn sink(level: c_int, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: log_shim.c pasa siempre una cadena terminada en nulo.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    if text.is_empty() {
        return;
    }
    match level {
        0 => tracing::debug!(target: "nucleo", "{text}"),
        1 => tracing::info!(target: "nucleo", "{text}"),
        2 => tracing::warn!(target: "nucleo", "{text}"),
        _ => tracing::error!(target: "nucleo", "{text}"),
    }
    remember(text);
}

/// Guarda una línea para `recent_core_logs`.
pub(crate) fn remember(text: &str) {
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if recent.len() == RECENT_LINES {
        recent.pop_front();
    }
    recent.push_back(text.to_owned());
}

/// Copia de las últimas líneas que escribió el núcleo (la más reciente al final).
pub fn recent_core_logs() -> Vec<String> {
    RECENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}
