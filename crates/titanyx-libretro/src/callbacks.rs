use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use crate::ffi;

/// Estado de los mandos. Va aparte de [`Frontend`] porque algunos núcleos
/// (Dolphin) lo consultan desde su propio hilo.
pub trait InputSource: Send + Sync {
    /// Respuesta a `retro_input_state`.
    fn input_state(&self, port: u32, device: u32, index: u32, id: u32) -> i16;

    /// El juego hace vibrar un mando. `strong` distingue el motor grande del
    /// pequeño; `strength` va de 0 (parado) a 65535.
    fn set_rumble(&self, _port: u32, _strong: bool, _strength: u16) {}
}

/// Lo que el proceso runner implementa para recibir vídeo/audio y dar input.
pub trait Frontend {
    fn input(&self) -> Arc<dyn InputSource>;
    fn video_frame(&mut self, frame: VideoFrame<'_>);
    /// Muestras estéreo intercaladas (L, R, L, R…) acumuladas durante un `retro_run`.
    fn audio_batch(&mut self, interleaved: &[i16]);

    /// El núcleo pide dibujar por GPU (PS2, GameCube, Wii…). Si se acepta, el
    /// contexto debe quedar activo en este hilo y el frontend rellena
    /// `get_current_framebuffer` y `get_proc_address`.
    fn hw_render(&mut self, _callback: &mut ffi::retro_hw_render_callback) -> bool {
        false
    }

    /// Juego cargado: preparar un framebuffer de al menos el tamaño máximo.
    /// Justo después se avisa al núcleo de que ya puede dibujar.
    fn hw_prepare(&mut self, _geometry: &ffi::retro_game_geometry) {}

    /// El núcleo quiere cerrar la partida (el juego apagó la consola).
    fn shutdown(&mut self) {}

    fn av_info_changed(&mut self, _info: &ffi::retro_system_av_info) {}
    fn set_rotation(&mut self, _rotation: u32) {}
    fn set_geometry(&mut self, _geometry: &ffi::retro_game_geometry) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Xrgb1555,
    Xrgb8888,
    Rgb565,
}

#[derive(Debug)]
pub enum VideoFrame<'a> {
    Software {
        data: &'a [u8],
        width: u32,
        height: u32,
        pitch: usize,
        format: PixelFormat,
    },
    /// El frame ya está en el framebuffer GL/Vulkan del frontend.
    Hardware { width: u32, height: u32 },
    /// El núcleo repite el frame anterior (GET_CAN_DUPE).
    Duplicate,
}

pub(crate) struct Session {
    pub frontend: Box<dyn Frontend>,
    pub env: EnvState,
    /// Se reutiliza entre frames: cero asignaciones en el bucle caliente.
    pub audio: Vec<i16>,
}

pub(crate) struct EnvState {
    pub pixel_format: PixelFormat,
    pub system_dir: CString,
    pub save_dir: CString,
    /// El `CString` vive en el heap: su puntero sigue siendo válido aunque el
    /// mapa se redimensione, que es lo que exige GET_VARIABLE.
    pub variables: HashMap<CString, CString>,
    pub variables_dirty: bool,
    /// Avisos de creación y destrucción del contexto GPU, si el núcleo lo usa.
    pub hw: Option<HwContext>,
}

#[derive(Clone, Copy)]
pub(crate) struct HwContext {
    pub reset: ffi::retro_hw_context_reset_t,
    pub destroy: ffi::retro_hw_context_reset_t,
}

thread_local! {
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// Mandos del núcleo activo, legibles desde cualquier hilo.
static INPUT: RwLock<Option<Arc<dyn InputSource>>> = RwLock::new(None);

pub(crate) fn install(session: Session) {
    *INPUT.write().unwrap_or_else(|e| e.into_inner()) = Some(session.frontend.input());
    SESSION.with(|cell| *cell.borrow_mut() = Some(session));
}

fn in_session_thread() -> bool {
    SESSION.with(|cell| cell.try_borrow().map_or(true, |s| s.is_some()))
}

pub(crate) fn uninstall() {
    INPUT.write().unwrap_or_else(|e| e.into_inner()).take();
    SESSION.with(|cell| cell.borrow_mut().take());
}

/// Avisos que solo se registran una vez por proceso (evita inundar el log
/// con un mensaje por frame).
static WARNED_OTHER_THREAD: AtomicBool = AtomicBool::new(false);
static WARNED_REENTRANT: AtomicBool = AtomicBool::new(false);
static UNSUPPORTED_SEEN: Mutex<Vec<c_uint>> = Mutex::new(Vec::new());

pub(crate) fn with_session<R>(fallback: R, f: impl FnOnce(&mut Session) -> R) -> R {
    SESSION.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => match guard.as_mut() {
            Some(session) => f(session),
            None => {
                // Hay núcleos que llaman a los callbacks desde hilos propios
                // (audio, CD…). Aquí no hay sesión: se responde con el valor
                // neutro y se deja constancia una vez.
                if !WARNED_OTHER_THREAD.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        "el núcleo llamó a un callback desde otro hilo; se ignora esa llamada"
                    );
                }
                fallback
            }
        },
        Err(_) => {
            if !WARNED_REENTRANT.swap(true, Ordering::Relaxed) {
                tracing::error!("callback libretro reentrante ignorado");
            }
            fallback
        }
    })
}

pub(crate) fn flush_audio() {
    with_session((), |s| {
        if !s.audio.is_empty() {
            s.frontend.audio_batch(&s.audio);
            s.audio.clear();
        }
    });
}

pub(crate) unsafe extern "C" fn environment(cmd: c_uint, data: *mut c_void) -> bool {
    if !in_session_thread() {
        tracing::debug!(cmd, "comando de entorno desde otro hilo");
    }
    with_session(false, |s| {
        // SAFETY: cada rama interpreta `data` según el tipo que libretro.h
        // documenta para ese comando; el núcleo garantiza que es válido.
        unsafe { handle_environment(s, cmd, data) }
    })
}

unsafe fn handle_environment(s: &mut Session, cmd: c_uint, data: *mut c_void) -> bool {
    use ffi::*;
    match cmd {
        RETRO_ENVIRONMENT_GET_CAN_DUPE | RETRO_ENVIRONMENT_GET_INPUT_BITMASKS => {
            if !data.is_null() {
                unsafe { *data.cast::<bool>() = true };
            }
            true
        }
        RETRO_ENVIRONMENT_SET_PIXEL_FORMAT => {
            let format = match unsafe { *data.cast::<c_uint>() } {
                RETRO_PIXEL_FORMAT_0RGB1555 => PixelFormat::Xrgb1555,
                RETRO_PIXEL_FORMAT_XRGB8888 => PixelFormat::Xrgb8888,
                RETRO_PIXEL_FORMAT_RGB565 => PixelFormat::Rgb565,
                _ => return false,
            };
            s.env.pixel_format = format;
            true
        }
        RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY | RETRO_ENVIRONMENT_GET_CORE_ASSETS_DIRECTORY => {
            if !data.is_null() {
                // SAFETY: `data` apunta a `*const c_char` según libretro.h.
                unsafe { *data.cast::<*const c_char>() = s.env.system_dir.as_ptr() };
            }
            true
        }
        RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
            unsafe { *data.cast::<*const c_char>() = s.env.save_dir.as_ptr() };
            true
        }
        RETRO_ENVIRONMENT_GET_LANGUAGE => {
            if !data.is_null() {
                unsafe { *data.cast::<c_uint>() = RETRO_LANGUAGE_SPANISH };
            }
            true
        }
        RETRO_ENVIRONMENT_SET_VARIABLES => {
            let mut cursor = data.cast::<retro_variable>().cast_const();
            unsafe {
                while !(*cursor).key.is_null() {
                    let key = CStr::from_ptr((*cursor).key).to_owned();
                    // Formato: "Descripción; defecto|opción2|opción3"
                    let spec = CStr::from_ptr((*cursor).value).to_string_lossy();
                    // `RUST_LOG=opciones=debug` lista lo que se puede ajustar.
                    tracing::debug!(target: "opciones", "{} = {spec}", key.to_string_lossy());
                    let default = spec
                        .split_once(';')
                        .and_then(|(_, opts)| opts.trim().split('|').next())
                        .unwrap_or_default();
                    let value = CString::new(default).unwrap_or_default();
                    s.env.variables.entry(key).or_insert(value);
                    cursor = cursor.add(1);
                }
            }
            true
        }
        RETRO_ENVIRONMENT_GET_VARIABLE => {
            let var = unsafe { &mut *data.cast::<retro_variable>() };
            let key = unsafe { CStr::from_ptr(var.key) };
            match s.env.variables.get(key) {
                Some(value) => {
                    var.value = value.as_ptr();
                    true
                }
                None => false,
            }
        }
        RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE => {
            unsafe { *data.cast::<bool>() = std::mem::take(&mut s.env.variables_dirty) };
            true
        }
        RETRO_ENVIRONMENT_SET_HW_RENDER => {
            let callback = unsafe { &mut *data.cast::<retro_hw_render_callback>() };
            if callback.context_type == RETRO_HW_CONTEXT_NONE {
                s.env.hw = None;
                return true;
            }
            let accepted = s.frontend.hw_render(callback);
            if accepted {
                s.env.hw = Some(HwContext {
                    reset: callback.context_reset,
                    destroy: callback.context_destroy,
                });
            }
            accepted
        }
        RETRO_ENVIRONMENT_GET_PREFERRED_HW_RENDER => {
            if !data.is_null() {
                // SAFETY: `data` apunta a `retro_hw_context_type`.
                unsafe { *data.cast::<c_uint>() = RETRO_HW_CONTEXT_OPENGL_CORE };
            }
            true
        }
        // El frontend solo toca el contexto para leer la imagen y lo deja como
        // estaba: equivale a que el núcleo tenga uno propio.
        RETRO_ENVIRONMENT_SET_HW_SHARED_CONTEXT => true,
        RETRO_ENVIRONMENT_SHUTDOWN => {
            s.frontend.shutdown();
            true
        }
        RETRO_ENVIRONMENT_SET_MESSAGE => {
            // SAFETY: `data` apunta a `retro_message` con una cadena válida.
            let text = unsafe {
                let message = data.cast::<retro_message>();
                if message.is_null() || (*message).msg.is_null() {
                    return true;
                }
                CStr::from_ptr((*message).msg)
                    .to_string_lossy()
                    .into_owned()
            };
            crate::log::remember(&text);
            tracing::info!(target: "nucleo", "{text}");
            true
        }
        RETRO_ENVIRONMENT_SET_SYSTEM_AV_INFO => {
            let info = unsafe { &*data.cast::<retro_system_av_info>() };
            s.frontend.av_info_changed(info);
            true
        }
        RETRO_ENVIRONMENT_SET_GEOMETRY => {
            if !data.is_null() {
                // SAFETY: `data` apunta a `retro_game_geometry`.
                let geometry = unsafe { &*data.cast::<retro_game_geometry>() };
                s.frontend.set_geometry(geometry);
            }
            true
        }
        RETRO_ENVIRONMENT_SET_ROTATION => {
            if !data.is_null() {
                // SAFETY: `data` apunta a `c_uint` (0=0°, 1=90° CCW, 2=180°, 3=270° CCW).
                let rot = unsafe { *data.cast::<c_uint>() };
                s.frontend.set_rotation(rot);
            }
            true
        }
        RETRO_ENVIRONMENT_SET_SUPPORT_NO_GAME
        | RETRO_ENVIRONMENT_SET_INPUT_DESCRIPTORS
        | RETRO_ENVIRONMENT_SET_CONTROLLER_INFO
        | RETRO_ENVIRONMENT_SET_SUBSYSTEM_INFO => true,
        RETRO_ENVIRONMENT_GET_OVERSCAN => {
            if !data.is_null() {
                // SAFETY: `data` apunta a `bool`.
                unsafe { *data.cast::<bool>() = false };
            }
            true
        }
        RETRO_ENVIRONMENT_GET_RUMBLE_INTERFACE => {
            // SAFETY: el núcleo pasa un `retro_rumble_interface` escribible.
            unsafe { (*data.cast::<retro_rumble_interface>()).set_rumble_state = set_rumble_state };
            true
        }
        RETRO_ENVIRONMENT_GET_LOG_INTERFACE => {
            // SAFETY: el núcleo pasa un `retro_log_callback` escribible.
            unsafe { (*data.cast::<retro_log_callback>()).log = crate::log::printf_for_core() };
            true
        }
        _ => {
            // Una vez por comando: saber qué pide el núcleo y no damos es
            // clave para diagnosticar cuelgues o funciones que faltan.
            let mut seen = UNSUPPORTED_SEEN.lock().unwrap_or_else(|e| e.into_inner());
            if !seen.contains(&cmd) {
                seen.push(cmd);
                tracing::info!(
                    cmd = cmd & !RETRO_ENVIRONMENT_EXPERIMENTAL,
                    experimental = cmd & RETRO_ENVIRONMENT_EXPERIMENTAL != 0,
                    "comando de entorno no soportado"
                );
            }
            false
        }
    }
}

pub(crate) unsafe extern "C" fn video_refresh(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    with_session((), |s| {
        let frame = if data.is_null() {
            VideoFrame::Duplicate
        } else if data == ffi::RETRO_HW_FRAME_BUFFER_VALID {
            VideoFrame::Hardware { width, height }
        } else {
            // SAFETY: libretro garantiza `pitch * height` bytes legibles durante la llamada.
            let bytes =
                unsafe { std::slice::from_raw_parts(data.cast::<u8>(), pitch * height as usize) };
            VideoFrame::Software {
                data: bytes,
                width,
                height,
                pitch,
                format: s.env.pixel_format,
            }
        };
        s.frontend.video_frame(frame);
    });
}

pub(crate) unsafe extern "C" fn audio_sample(left: i16, right: i16) {
    with_session((), |s| s.audio.extend_from_slice(&[left, right]));
}

pub(crate) unsafe extern "C" fn audio_sample_batch(data: *const i16, frames: usize) -> usize {
    // Si no hay sesión en este hilo se declara el lote como consumido: devolver
    // 0 hace que algunos núcleos reintenten sin fin (cuelgue del juego).
    with_session(frames, |s| {
        // SAFETY: el núcleo entrega `frames` pares estéreo contiguos.
        let samples = unsafe { std::slice::from_raw_parts(data, frames * 2) };
        s.audio.extend_from_slice(samples);
        frames
    })
}

/// Nada que hacer: el runner lee los mandos antes de cada frame.
pub(crate) unsafe extern "C" fn input_poll() {}

pub(crate) unsafe extern "C" fn input_state(
    port: c_uint,
    device: c_uint,
    index: c_uint,
    id: c_uint,
) -> i16 {
    let input = INPUT.read().unwrap_or_else(|e| e.into_inner());
    input
        .as_ref()
        .map_or(0, |i| i.input_state(port, device, index, id))
}

unsafe extern "C" fn set_rumble_state(port: c_uint, effect: c_uint, strength: u16) -> bool {
    let input = INPUT.read().unwrap_or_else(|e| e.into_inner());
    input.as_ref().is_some_and(|i| {
        i.set_rumble(port, effect == ffi::RETRO_RUMBLE_STRONG, strength);
        true
    })
}
