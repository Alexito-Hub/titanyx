//! Prueba de extremo a extremo del host libretro con `titanyx-testcore`:
//! carga dinámica, callbacks de vídeo/audio/input y savestates.
//!
//! Requiere el núcleo compilado: `cargo build -p titanyx-testcore`
//! (mismo perfil que los tests).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use titanyx_libretro::ffi::*;
use titanyx_libretro::{Core, CoreDirs, Frontend, InputSource, PixelFormat, VideoFrame};

#[derive(Default)]
struct Record {
    frames: u32,
    last_size: Option<(u32, u32, usize)>,
    last_format: Option<PixelFormat>,
    /// Píxel (x, y) = (180, 120) del último frame, en XRGB8888.
    probe: Option<u32>,
    audio_samples: usize,
    max_abs_sample: i16,
}

/// Botones del puerto 0, como máscara RetroPad.
#[derive(Default)]
struct Pad(AtomicU16);

impl InputSource for Pad {
    fn input_state(&self, port: u32, device: u32, _index: u32, id: u32) -> i16 {
        let buttons = self.0.load(Ordering::Relaxed);
        match (port, device, id) {
            (0, RETRO_DEVICE_JOYPAD, RETRO_DEVICE_ID_JOYPAD_MASK) => buttons as i16,
            (0, RETRO_DEVICE_JOYPAD, id) if id < 16 => i16::from(buttons & (1 << id) != 0),
            _ => 0,
        }
    }
}

struct Mock(Rc<RefCell<Record>>, Arc<Pad>);

impl Frontend for Mock {
    fn video_frame(&mut self, frame: VideoFrame<'_>) {
        let mut r = self.0.borrow_mut();
        r.frames += 1;
        if let VideoFrame::Software {
            data,
            width,
            height,
            pitch,
            format,
        } = frame
        {
            r.last_size = Some((width, height, pitch));
            r.last_format = Some(format);
            let offset = 120 * pitch + 180 * 4;
            r.probe = Some(u32::from_le_bytes(
                data[offset..offset + 4].try_into().unwrap(),
            ));
        }
    }

    fn audio_batch(&mut self, interleaved: &[i16]) {
        let mut r = self.0.borrow_mut();
        r.audio_samples += interleaved.len();
        let peak = interleaved
            .iter()
            .map(|s| s.saturating_abs())
            .max()
            .unwrap_or(0);
        r.max_abs_sample = r.max_abs_sample.max(peak);
    }

    fn input(&self) -> Arc<dyn InputSource> {
        self.1.clone()
    }
}

fn testcore_path() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let name = format!(
        "{}titanyx_testcore.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    );
    let path = target.join(profile).join(name);
    assert!(
        path.exists(),
        "falta {}: ejecuta `cargo build -p titanyx-testcore` antes",
        path.display()
    );
    path
}

fn square_position(state: &[u8]) -> (i32, i32) {
    (
        i32::from_le_bytes(state[8..12].try_into().unwrap()),
        i32::from_le_bytes(state[12..16].try_into().unwrap()),
    )
}

/// Un solo test: libretro admite un núcleo por proceso.
#[test]
fn host_runs_test_core_end_to_end() {
    let temp = std::env::temp_dir().join(format!("titanyx-testcore-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let rom = temp.join("dummy.test");
    std::fs::write(&rom, b"TITANYX").unwrap();
    let dirs = CoreDirs {
        system: temp.clone(),
        saves: temp.clone(),
    };

    let record = Rc::new(RefCell::new(Record::default()));
    let pad = Arc::new(Pad::default());
    let mut core = Core::load(
        &testcore_path(),
        Box::new(Mock(record.clone(), pad.clone())),
        &dirs,
    )
    .unwrap();
    assert_eq!(core.info().name, "Titanyx Test Core");
    assert_eq!(core.info().extensions, ["bin", "test"]);

    // Un segundo núcleo en el mismo proceso debe rechazarse.
    let second = Core::load(
        &testcore_path(),
        Box::new(Mock(record.clone(), pad.clone())),
        &dirs,
    );
    assert!(second.is_err());

    core.load_game(&rom).unwrap();
    // El registro del núcleo pasa por el puente C con el formato ya aplicado.
    assert!(
        titanyx_libretro::recent_core_logs()
            .iter()
            .any(|l| l == "Titanyx Test Core: juego cargado, 800 pares de audio por frame"),
        "{:?}",
        titanyx_libretro::recent_core_logs()
    );
    assert_eq!(core.av_info().timing.fps, 60.0);
    assert_eq!(core.av_info().timing.sample_rate, 48_000.0);

    // --- Vídeo y audio: 60 frames = 1 segundo emulado.
    for _ in 0..60 {
        core.run_frame();
    }
    {
        let r = record.borrow();
        assert_eq!(r.frames, 60);
        assert_eq!(r.last_size, Some((320, 240, 1280)));
        assert_eq!(
            r.last_format,
            Some(PixelFormat::Xrgb8888),
            "SET_PIXEL_FORMAT llegó al host"
        );
        assert_eq!(
            r.audio_samples,
            60 * 800 * 2,
            "48 000 pares estéreo por segundo"
        );
        assert!(r.max_abs_sample > 5_000, "el tono no es silencio");
    }

    // --- Savestate antes de mover el cuadrado.
    let before = core.save_state().unwrap();
    assert_eq!(before.len(), 16);
    let start = square_position(&before);

    // --- Input: 10 frames con DERECHA → x avanza 10 × 2 px.
    pad.0
        .store(1 << RETRO_DEVICE_ID_JOYPAD_RIGHT, Ordering::Relaxed);
    for _ in 0..10 {
        core.run_frame();
    }
    let moved = square_position(&core.save_state().unwrap());
    assert_eq!(moved, (start.0 + 20, start.1));
    // El cuadrado (blanco, x 168..192, y 108..132) cubre el píxel de prueba (180, 120).
    assert_eq!(
        record.borrow().probe.map(|p| p & 0x00ff_ffff),
        Some(0x00ff_ffff)
    );

    // --- B silencia el audio.
    {
        let mut r = record.borrow_mut();
        pad.0
            .store(1 << RETRO_DEVICE_ID_JOYPAD_B, Ordering::Relaxed);
        r.max_abs_sample = 0;
    }
    core.run_frame();
    assert_eq!(record.borrow().max_abs_sample, 0);

    // --- Cargar el estado devuelve el cuadrado a su sitio.
    core.load_state(&before).unwrap();
    assert_eq!(square_position(&core.save_state().unwrap()), start);

    // --- Al soltar el núcleo se puede cargar otro.
    drop(core);
    let again = Core::load(&testcore_path(), Box::new(Mock(record, pad)), &dirs);
    assert!(again.is_ok(), "CORE_ACTIVE se libera en Drop");
    drop(again);

    std::fs::remove_dir_all(&temp).ok();
}
