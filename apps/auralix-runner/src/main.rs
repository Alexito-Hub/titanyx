//! `auralix-runner '<LaunchSpec JSON>'`
//!
//! Un proceso por partida: al salir, el SO recupera toda la memoria del
//! núcleo (texturas, cachés JIT de PS2/GC, etc.) aunque el núcleo tenga fugas.

mod frontend;
mod ipc;
mod stats;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::Context;
use auralix_input::{Gamepads, MAX_PORTS, PortState, keyboard_buttons};
use auralix_ipc::{FromRunner, LaunchSpec, ToRunner};
use auralix_libretro::{Core, CoreDirs};
use sdl3::audio::{AudioFormat, AudioSpec};
use sdl3::event::Event;
use sdl3::keyboard::Scancode;
use sdl3::pixels::PixelFormat;

use frontend::{RunnerFrontend, Shared};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("info").init();

    let arg = std::env::args().nth(1).context("falta el LaunchSpec")?;
    // `@ruta.json` lee el spec de un fichero (PowerShell 5.1 rompe las comillas
    // de un JSON pasado como argumento a un ejecutable nativo).
    let arg = match arg.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path).with_context(|| format!("no se pudo leer {path}"))?,
        None => arg,
    };
    let spec = LaunchSpec::from_arg(arg.trim_start_matches('\u{feff}'))?;
    let control = ipc::connect(&spec.socket_name);

    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let audio = sdl.audio()?;
    let mut gamepads = Gamepads::new(sdl.gamepad()?);

    let shared = Rc::new(RefCell::new(Shared::default()));
    let core_dirs = CoreDirs { system: spec.system_dir.clone(), saves: spec.save_dir.clone() };
    std::fs::create_dir_all(&core_dirs.saves)?;

    let mut core = Core::load(&spec.core_path, Box::new(RunnerFrontend::new(shared.clone())), &core_dirs)?;
    core.load_game(&spec.rom_path)?;
    let av = *core.av_info();

    let geometry = av.geometry;
    let mut window = video.window("Auralix", geometry.base_width.max(320) * 3, geometry.base_height.max(240) * 3);
    window.position_centered().resizable();
    if spec.fullscreen {
        window.fullscreen();
    }
    let mut canvas = window.build()?.into_canvas();
    let textures = canvas.texture_creator();
    let mut texture = textures.create_texture_streaming(
        PixelFormat::XRGB8888,
        geometry.max_width.max(1),
        geometry.max_height.max(1),
    )?;

    // SDL3 remuestrea de la frecuencia del núcleo a la del dispositivo.
    let core_audio = AudioSpec {
        freq: Some(av.timing.sample_rate.round() as i32),
        channels: Some(2),
        format: Some(AudioFormat::S16LE),
    };
    let stream = audio.default_playback_device().open_device_stream(Some(&core_audio))?;
    stream.resume()?;
    shared.borrow_mut().audio = Some(stream);

    if let Some(control) = &control {
        control.send(&FromRunner::Started { core: core.info().name.clone(), fps: av.timing.fps });
    }

    let frame_time = Duration::from_secs_f64(1.0 / av.timing.fps.max(1.0));
    let mut events = sdl.event_pump()?;
    let mut ports = [PortState::default(); MAX_PORTS];
    let mut paused = false;
    let mut next_frame = Instant::now();
    let sample_rate = av.timing.sample_rate;
    let mut stats = stats::FrameStats::new(av.timing.fps);
    // Solo para pruebas automáticas: cerrar tras N segundos.
    let exit_after = std::env::var("AURALIX_EXIT_AFTER_SECS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|secs| Instant::now() + Duration::from_secs_f64(secs));

    'main: loop {
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. } | Event::KeyDown { scancode: Some(Scancode::Escape), .. } => break 'main,
                Event::GamepadAdded { which, .. } => gamepads.on_added(which),
                Event::GamepadRemoved { which, .. } => gamepads.on_removed(which),
                _ => {}
            }
        }

        if let Some(control) = &control {
            while let Some(message) = control.try_recv() {
                match message {
                    ToRunner::Quit => break 'main,
                    ToRunner::Pause => paused = true,
                    ToRunner::Resume => paused = false,
                    ToRunner::Reset => core.reset(),
                    ToRunner::SaveState { slot } => match core.save_state() {
                        Ok(state) => {
                            std::fs::write(spec.save_dir.join(format!("state{slot}.bin")), state)?;
                            control.send(&FromRunner::StateSaved { slot });
                        }
                        Err(error) => control.send(&FromRunner::Error(error.to_string())),
                    },
                    ToRunner::LoadState { slot } => {
                        let state = std::fs::read(spec.save_dir.join(format!("state{slot}.bin")))?;
                        if let Err(error) = core.load_state(&state) {
                            control.send(&FromRunner::Error(error.to_string()));
                        }
                    }
                }
            }
        }

        if paused {
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        if exit_after.is_some_and(|deadline| Instant::now() >= deadline) {
            break 'main;
        }

        gamepads.snapshot(&mut ports);
        // El teclado actúa como mando del puerto 0 (útil sin mando físico).
        ports[0].buttons |= keyboard_buttons(&events.keyboard_state());
        shared.borrow_mut().ports = ports;
        let work_start = Instant::now();
        core.run_frame();

        {
            let shared = shared.borrow();
            if let Some((width, height)) = shared.frame_size {
                // Solo el rectángulo del frame: la textura mide max_width × max_height.
                let src = sdl3::rect::Rect::new(0, 0, width, height);
                texture.update(src, &shared.frame, width as usize * 4)?;
                canvas.clear();
                canvas.copy(&texture, src, None)?;
                canvas.present();
            }
        }

        let queued = shared.borrow().audio.as_ref().and_then(|a| a.queued_bytes().ok()).unwrap_or(0);
        stats.frame_done(work_start.elapsed(), queued, sample_rate);

        // Ritmo base por reloj. TODO: sincronizar contra la cola de audio
        // (dynamic rate control) para evitar crujidos sin depender de vsync.
        next_frame += frame_time;
        let now = Instant::now();
        if next_frame > now {
            std::thread::sleep(next_frame - now);
        } else {
            next_frame = now;
        }
    }

    stats.report();
    drop(core);
    if let Some(control) = &control {
        control.send(&FromRunner::Exited);
    }
    Ok(())
}
