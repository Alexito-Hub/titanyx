//! Núcleo libretro sintético (`titanyx_testcore.dll|so|dylib`).
//!
//! Sirve para verificar el frontend sin ROMs comerciales:
//! - **Vídeo**: 320×240 XRGB8888, degradado animado + cuadrado blanco.
//! - **Input**: la cruceta (puerto 0) mueve el cuadrado; A/B cambian el tono.
//! - **Audio**: 48 kHz estéreo, onda senoidal (440 Hz; 880 con A; mudo con B).
//! - **Savestates**: 16 bytes (frame, x, y).
//!
//! Acepta cualquier fichero como "juego": su contenido se ignora.
//!
//! Modos de fallo para probar el frontend (variables de entorno):
//! - `TITANYX_TESTCORE_HANG_AT=<frame>`: `retro_run` se bloquea 5 s en ese frame.
//! - `TITANYX_TESTCORE_BIG_FRAME_AT=<frame>`: desde ese frame entrega imágenes
//!   de 640×480, mayores que el máximo anunciado (320×240).

use std::ffi::{c_uint, c_void};
use std::sync::Mutex;

use titanyx_libretro::ffi::*;

pub const WIDTH: u32 = 320;
pub const HEIGHT: u32 = 240;
pub const FPS: f64 = 60.0;
pub const SAMPLE_RATE: f64 = 48_000.0;
/// Pares estéreo por frame (48000 / 60).
pub const AUDIO_FRAMES: usize = 800;
pub const SQUARE: i32 = 24;
/// Píxeles que avanza el cuadrado por frame con la cruceta.
pub const SPEED: i32 = 2;
pub const STATE_SIZE: usize = 16;

struct Callbacks {
    environment: Option<retro_environment_t>,
    video: Option<retro_video_refresh_t>,
    audio_batch: Option<retro_audio_sample_batch_t>,
    input_poll: Option<retro_input_poll_t>,
    input_state: Option<retro_input_state_t>,
}

struct State {
    frame: u64,
    x: i32,
    y: i32,
    phase: f32,
    pixels: Vec<u32>,
    audio: Vec<i16>,
}

static CALLBACKS: Mutex<Callbacks> = Mutex::new(Callbacks {
    environment: None,
    video: None,
    audio_batch: None,
    input_poll: None,
    input_state: None,
});

static STATE: Mutex<State> = Mutex::new(State {
    frame: 0,
    x: (WIDTH as i32 - SQUARE) / 2,
    y: (HEIGHT as i32 - SQUARE) / 2,
    phase: 0.0,
    pixels: Vec::new(),
    audio: Vec::new(),
});

fn callbacks() -> std::sync::MutexGuard<'static, Callbacks> {
    CALLBACKS.lock().unwrap_or_else(|e| e.into_inner())
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_api_version() -> c_uint {
    RETRO_API_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_environment(cb: retro_environment_t) {
    callbacks().environment = Some(cb);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_video_refresh(cb: retro_video_refresh_t) {
    callbacks().video = Some(cb);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample(_cb: retro_audio_sample_t) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_audio_sample_batch(cb: retro_audio_sample_batch_t) {
    callbacks().audio_batch = Some(cb);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_poll(cb: retro_input_poll_t) {
    callbacks().input_poll = Some(cb);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_input_state(cb: retro_input_state_t) {
    callbacks().input_state = Some(cb);
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_set_controller_port_device(_port: c_uint, _device: c_uint) {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_init() {
    let mut s = state();
    s.pixels = vec![0; (WIDTH * HEIGHT) as usize];
    s.audio = vec![0; AUDIO_FRAMES * 2];
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_deinit() {
    let mut s = state();
    s.pixels = Vec::new();
    s.audio = Vec::new();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_info(info: *mut retro_system_info) {
    // SAFETY: el frontend pasa un puntero válido; las cadenas son estáticas.
    unsafe {
        *info = retro_system_info {
            library_name: c"Titanyx Test Core".as_ptr(),
            library_version: c"1.0".as_ptr(),
            valid_extensions: c"bin|test".as_ptr(),
            need_fullpath: false,
            block_extract: false,
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut retro_system_av_info) {
    // SAFETY: el frontend pasa un puntero válido.
    unsafe {
        *info = retro_system_av_info {
            geometry: retro_game_geometry {
                base_width: WIDTH,
                base_height: HEIGHT,
                max_width: WIDTH,
                max_height: HEIGHT,
                aspect_ratio: 4.0 / 3.0,
            },
            timing: retro_system_timing {
                fps: FPS,
                sample_rate: SAMPLE_RATE,
            },
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_load_game(_game: *const retro_game_info) -> bool {
    let Some(environment) = callbacks().environment else {
        return false;
    };
    let mut format = RETRO_PIXEL_FORMAT_XRGB8888;
    // SAFETY: SET_PIXEL_FORMAT espera un `*const c_uint`.
    let accepted = unsafe {
        environment(
            RETRO_ENVIRONMENT_SET_PIXEL_FORMAT,
            (&raw mut format).cast::<c_void>(),
        )
    };

    // Registro con formato printf, como hacen los núcleos reales.
    let mut log = std::mem::MaybeUninit::<retro_log_callback>::uninit();
    // SAFETY: GET_LOG_INTERFACE rellena un `retro_log_callback`.
    if unsafe { environment(RETRO_ENVIRONMENT_GET_LOG_INTERFACE, log.as_mut_ptr().cast()) } {
        // SAFETY: el frontend devolvió `true`, así que inicializó la estructura.
        let log = unsafe { log.assume_init() };
        // SAFETY: cadena de formato y argumento coinciden (%d ↔ c_int).
        unsafe {
            (log.log)(
                1,
                c"Titanyx Test Core: juego cargado, %d pares de audio por frame".as_ptr(),
                AUDIO_FRAMES as std::ffi::c_int,
            )
        };
    }
    accepted
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_unload_game() {}

#[unsafe(no_mangle)]
pub extern "C" fn retro_reset() {
    let mut s = state();
    s.frame = 0;
    s.x = (WIDTH as i32 - SQUARE) / 2;
    s.y = (HEIGHT as i32 - SQUARE) / 2;
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_run() {
    let (video, audio_batch, input_poll, input_state) = {
        let cb = callbacks();
        (cb.video, cb.audio_batch, cb.input_poll, cb.input_state)
    };
    let (Some(video), Some(audio_batch), Some(input_poll), Some(input_state)) =
        (video, audio_batch, input_poll, input_state)
    else {
        return;
    };

    // SAFETY: callbacks entregados por el frontend antes de retro_run.
    let buttons = unsafe {
        input_poll();
        input_state(0, RETRO_DEVICE_JOYPAD, 0, RETRO_DEVICE_ID_JOYPAD_MASK) as u16
    };
    let pressed = |id: c_uint| buttons & (1 << id) != 0;

    let mut s = state();
    let s = &mut *s;
    s.frame += 1;
    let dx = i32::from(pressed(RETRO_DEVICE_ID_JOYPAD_RIGHT))
        - i32::from(pressed(RETRO_DEVICE_ID_JOYPAD_LEFT));
    let dy = i32::from(pressed(RETRO_DEVICE_ID_JOYPAD_DOWN))
        - i32::from(pressed(RETRO_DEVICE_ID_JOYPAD_UP));
    s.x = (s.x + dx * SPEED).clamp(0, WIDTH as i32 - SQUARE);
    s.y = (s.y + dy * SPEED).clamp(0, HEIGHT as i32 - SQUARE);

    draw(s);

    let (frequency, volume) = if pressed(RETRO_DEVICE_ID_JOYPAD_B) {
        (440.0, 0.0)
    } else if pressed(RETRO_DEVICE_ID_JOYPAD_A) {
        (880.0, 0.2)
    } else {
        (440.0, 0.2)
    };
    let step = std::f32::consts::TAU * frequency / SAMPLE_RATE as f32;
    for pair in s.audio.chunks_exact_mut(2) {
        let sample = (s.phase.sin() * volume * f32::from(i16::MAX)) as i16;
        pair[0] = sample;
        pair[1] = sample;
        s.phase = (s.phase + step) % std::f32::consts::TAU;
    }

    if env_frame("TITANYX_TESTCORE_HANG_AT", &HANG_AT) == Some(s.frame) {
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    let big =
        env_frame("TITANYX_TESTCORE_BIG_FRAME_AT", &BIG_FRAME_AT).is_some_and(|at| s.frame >= at);

    // SAFETY: los buffers viven en STATE (o en `big_frame`) durante toda la llamada.
    unsafe {
        if big {
            let big_frame: Vec<u32> = (0..BIG_W * BIG_H)
                .map(|i| {
                    if (i / BIG_W + i % BIG_W) % 64 < 32 {
                        0x00_40_80_c0
                    } else {
                        0x00_ff_ff_ff
                    }
                })
                .collect();
            video(big_frame.as_ptr().cast(), BIG_W, BIG_H, BIG_W as usize * 4);
        } else {
            video(s.pixels.as_ptr().cast(), WIDTH, HEIGHT, WIDTH as usize * 4);
        }
        audio_batch(s.audio.as_ptr(), AUDIO_FRAMES);
    }
}

/// Frame indicado en una variable de entorno (leída una sola vez).
fn env_frame(name: &str, cell: &'static std::sync::OnceLock<Option<u64>>) -> Option<u64> {
    *cell.get_or_init(|| std::env::var(name).ok().and_then(|v| v.parse().ok()))
}

static HANG_AT: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
static BIG_FRAME_AT: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
const BIG_W: u32 = 640;
const BIG_H: u32 = 480;

fn draw(s: &mut State) {
    let t = s.frame as u32;
    for (i, pixel) in s.pixels.iter_mut().enumerate() {
        let (x, y) = (i as u32 % WIDTH, i as u32 / WIDTH);
        let r = (x + t) & 0xff;
        let g = (y + t / 2) & 0xff;
        let b = 0x60;
        *pixel = (r << 16) | (g << 8) | b;
    }
    for y in s.y..s.y + SQUARE {
        let row = y as usize * WIDTH as usize;
        s.pixels[row + s.x as usize..row + (s.x + SQUARE) as usize].fill(0x00ff_ffff);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_serialize_size() -> usize {
    STATE_SIZE
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_serialize(data: *mut c_void, size: usize) -> bool {
    if size < STATE_SIZE {
        return false;
    }
    let s = state();
    let mut bytes = [0u8; STATE_SIZE];
    bytes[..8].copy_from_slice(&s.frame.to_le_bytes());
    bytes[8..12].copy_from_slice(&s.x.to_le_bytes());
    bytes[12..].copy_from_slice(&s.y.to_le_bytes());
    // SAFETY: el frontend garantiza `size` bytes escribibles.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast(), STATE_SIZE) };
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn retro_unserialize(data: *const c_void, size: usize) -> bool {
    if size < STATE_SIZE {
        return false;
    }
    let mut bytes = [0u8; STATE_SIZE];
    // SAFETY: el frontend garantiza `size` bytes legibles.
    unsafe { std::ptr::copy_nonoverlapping(data.cast(), bytes.as_mut_ptr(), STATE_SIZE) };
    let mut s = state();
    s.frame = u64::from_le_bytes(bytes[..8].try_into().unwrap_or_default());
    s.x = i32::from_le_bytes(bytes[8..12].try_into().unwrap_or_default());
    s.y = i32::from_le_bytes(bytes[12..].try_into().unwrap_or_default());
    true
}

static mut SAVE_RAM: [u8; 256] = [0; 256];

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_data(id: c_uint) -> *mut c_void {
    if id == RETRO_MEMORY_SAVE_RAM {
        std::ptr::addr_of_mut!(SAVE_RAM).cast()
    } else {
        std::ptr::null_mut()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_memory_size(id: c_uint) -> usize {
    if id == RETRO_MEMORY_SAVE_RAM { 256 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn retro_get_region() -> c_uint {
    0
}
