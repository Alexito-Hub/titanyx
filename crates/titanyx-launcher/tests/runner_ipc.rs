//! IPC real launcher ⇄ runner con el núcleo de prueba.
//!
//! Abre una ventana SDL unos instantes, así que no corre por defecto:
//!
//! ```text
//! cargo build -p titanyx -p titanyx-testcore
//! cargo test -p titanyx-launcher --test runner_ipc -- --ignored
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use titanyx_ipc::controls::default_gamepad_maps;
use titanyx_ipc::{FromRunner, ToRunner};
use titanyx_launcher::{Paths, RunnerLaunch, SessionEvent, System, launch_runner};

fn bin_dir() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    target.join(if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    })
}

fn wait_for(
    session: &titanyx_launcher::GameSession,
    timeout: Duration,
    mut accept: impl FnMut(&SessionEvent) -> bool,
) -> SessionEvent {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(event) = session.try_event() {
            if accept(&event) {
                return event;
            }
        }
        assert!(
            Instant::now() < deadline,
            "tiempo agotado esperando un evento de la sesión"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "abre una ventana SDL; requiere runner y testcore compilados"]
fn launcher_and_runner_talk_over_ipc() {
    let bin = bin_dir();
    // El runner es `titanyx.exe --runner` (un solo ejecutable).
    let runner_exe = bin.join(format!("titanyx{}", std::env::consts::EXE_SUFFIX));
    let core = bin.join(format!(
        "{}titanyx_testcore.{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_EXTENSION
    ));
    assert!(
        runner_exe.exists() && core.exists(),
        "compila antes: cargo build -p titanyx -p titanyx-testcore"
    );

    let work = std::env::temp_dir().join(format!("titanyx-ipc-{}", std::process::id()));
    std::fs::create_dir_all(&work).unwrap();
    let rom = work.join("dummy.test");
    std::fs::write(&rom, b"TITANYX").unwrap();
    let paths = Paths {
        runner_exe,
        cores_dir: bin.clone(),
        emulators_dir: work.join("emulators"),
        system_dir: work.clone(),
        saves_dir: work.clone(),
    };
    let runner = RunnerLaunch {
        core_path: &core,
        rom: &rom,
        save_dir: work.join("saves"),
        fullscreen: false,
        resume_state: false,
        embedded: true,
        auto_save_on_exit: true,
        volume_pct: 100,
        muted: false,
        core_options: Vec::new(),
        gamepad_maps: default_gamepad_maps(),
        keyboard_players: [true, false, false, false],
        port_device: None,
    };

    let session = launch_runner(System::Snes, &runner, &paths, Arc::new(|| {})).unwrap();

    // 1. El runner se conecta y anuncia el núcleo.
    let started = wait_for(&session, Duration::from_secs(20), |e| {
        matches!(e, SessionEvent::Runner(FromRunner::Started { .. }))
    });
    match started {
        SessionEvent::Runner(FromRunner::Started { core, fps }) => {
            assert_eq!(core, "Titanyx Test Core");
            assert_eq!(fps, 60.0);
        }
        other => panic!("evento inesperado: {other:?}"),
    }

    // 2. Verificar que llegan frames RGBA8 reales por memoria compartida sin abrir ventana SDL.
    let shm = session.shm.as_ref().expect("modo embebido crea SHM");
    let mut seq = 0u64;
    let mut rgba = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    let dims = loop {
        if let Some(d) = shm.latest_frame(&mut seq, &mut rgba) {
            break d;
        }
        assert!(Instant::now() < deadline, "no llegaron frames por SHM");
        std::thread::sleep(Duration::from_millis(16));
    };
    assert!(dims.0 > 0 && dims.1 > 0 && rgba.len() == (dims.0 * dims.1 * 4) as usize);

    // 3. Ida y vuelta de un comando: guardar estado en la ranura 1.
    assert!(session.send(&ToRunner::SaveState { slot: 1 }));
    wait_for(&session, Duration::from_secs(5), |e| {
        matches!(e, SessionEvent::Runner(FromRunner::StateSaved { slot: 1 }))
    });
    assert_eq!(
        std::fs::read(work.join("saves").join("dummy.state1.bin"))
            .unwrap()
            .len(),
        16
    );

    // 3. Cierre ordenado: Quit → Exited (por IPC) → Exited (proceso, código 0).
    session.stop();
    wait_for(&session, Duration::from_secs(5), |e| {
        matches!(e, SessionEvent::Runner(FromRunner::Exited))
    });
    match wait_for(&session, Duration::from_secs(5), |e| {
        matches!(e, SessionEvent::Exited(_))
    }) {
        SessionEvent::Exited(status) => assert_eq!(status.and_then(|s| s.code()), Some(0)),
        other => panic!("evento inesperado: {other:?}"),
    }

    std::fs::remove_dir_all(&work).ok();
}
