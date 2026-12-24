//! Prueba un núcleo real sin abrir la interfaz: lanza el runner como lo hace
//! Titanyx (sin ventana, imagen por memoria compartida), pulsa botones y
//! guarda capturas `.ppm`.
//!
//! ```text
//! cargo build -p titanyx
//! cargo run -p titanyx-launcher --example probar_nucleo -- \
//!     <consola> <núcleo.dll> <juego|-> <carpeta system> <carpeta salida> <guion> [opción=valor…]
//! ```
//!
//! El guion son pasos separados por comas: `5` captura a los 5 s y
//! `7:start` pulsa Start a los 7 s (`7:start:2` la mantiene 2 s). Los botones
//! se llaman como en `controls.toml`. Con `-` como juego, arranca la consola
//! sin disco.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use titanyx_ipc::controls::{PadTarget, default_gamepad_maps};
use titanyx_launcher::{Paths, RunnerLaunch, SessionEvent, System, launch_runner};

enum Step {
    Shot,
    Press(u32),
    Release(u32),
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [system, core, rom, system_dir, out, script, options @ ..] = args.as_slice() else {
        eprintln!(
            "uso: probar_nucleo <consola> <núcleo> <juego|-> <system> <salida> <guion> [opción=valor…]"
        );
        std::process::exit(2);
    };
    let system = System::from_id(system).expect("consola desconocida");
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("carpeta de salida");

    let mut steps: Vec<(f64, Step)> = Vec::new();
    for item in script.split(',') {
        let mut parts = item.split(':');
        let at: f64 = parts.next().and_then(|t| t.parse().ok()).expect("segundos");
        match parts.next() {
            None => steps.push((at, Step::Shot)),
            Some(name) => {
                let held: f64 = parts.next().map_or(0.15, |t| t.parse().expect("duración"));
                let bit = button(name).bit();
                steps.push((at, Step::Press(bit)));
                steps.push((at + held, Step::Release(bit)));
            }
        }
    }
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));

    // El ejemplo se compila en target/<perfil>/examples: el runner está al lado.
    let exe = std::env::current_exe().expect("ruta propia");
    let bin = exe
        .parent()
        .and_then(|p| p.parent())
        .expect("target/<perfil>");
    let paths = Paths {
        runner_exe: bin.join(format!("titanyx{}", std::env::consts::EXE_SUFFIX)),
        cores_dir: bin.to_path_buf(),
        emulators_dir: PathBuf::from(system_dir),
        system_dir: PathBuf::from(system_dir),
        saves_dir: out.clone(),
    };
    // Ruta nativa, como en la app: FBNeo no encuentra el juego si lleva `/`.
    let rom = match rom.as_str() {
        "-" => PathBuf::new(),
        path => PathBuf::from(path.replace('/', std::path::MAIN_SEPARATOR_STR)),
    };
    let runner = RunnerLaunch {
        core_path: core.as_ref(),
        rom: &rom,
        save_dir: out.join("saves"),
        fullscreen: false,
        resume_state: false,
        embedded: true,
        auto_save_on_exit: false,
        volume_pct: 0,
        muted: true,
        core_options: options
            .iter()
            .filter_map(|o| o.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        gamepad_maps: default_gamepad_maps(),
        keyboard_players: [true, false, false, false],
        port_device: system.port_device(),
    };
    let session =
        launch_runner(system, &runner, &paths, Arc::new(|| {})).expect("no se pudo lanzar");
    let shm = session.shm.as_ref().expect("modo embebido");

    let start = Instant::now();
    let (mut keys, mut seq, mut rgba, mut size) = (0u32, 0u64, Vec::new(), None);
    let mut steps = steps.into_iter().peekable();
    let end = Duration::from_secs(600);
    while steps.peek().is_some() && start.elapsed() < end {
        while let Some(event) = session.try_event() {
            println!("{:6.1}s {event:?}", start.elapsed().as_secs_f64());
            if matches!(event, SessionEvent::Exited(_)) {
                return;
            }
        }
        if let Some(new) = shm.latest_frame(&mut seq, &mut rgba) {
            size = Some(new);
        }
        while let Some((at, step)) = steps.next_if(|(at, _)| start.elapsed().as_secs_f64() >= *at) {
            match step {
                Step::Press(bit) => keys |= bit,
                Step::Release(bit) => keys &= !bit,
                Step::Shot => match size {
                    Some((w, h)) => {
                        let path = out.join(format!("{at:05.1}.ppm"));
                        let mut data = format!("P6\n{w} {h}\n255\n").into_bytes();
                        data.extend(rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
                        std::fs::File::create(&path)
                            .and_then(|mut f| f.write_all(&data))
                            .expect("guardar captura");
                        println!(
                            "{at:6.1}s captura {w}x{h} a {:.1} fps, aspecto {:.2}",
                            shm.fps(),
                            shm.aspect_ratio()
                        );
                    }
                    None => println!("{at:6.1}s sin imagen todavía"),
                },
            }
        }
        shm.set_keyboard([keys, 0, 0, 0]);
        std::thread::sleep(Duration::from_millis(5));
    }
    session.stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match session.try_event() {
            Some(SessionEvent::Exited(status)) => return println!("cierre: {status:?}"),
            Some(event) => println!("{event:?}"),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    println!("el runner no se cerró en 10 s");
    session.force_kill();
}

fn button(name: &str) -> PadTarget {
    PadTarget::ALL
        .into_iter()
        .find(|t| serde_json::to_string(t).is_ok_and(|n| n.trim_matches('"') == name))
        .unwrap_or_else(|| panic!("botón desconocido: {name}"))
}
