//! Modo runner de Titanyx: `titanyx.exe --runner '<LaunchSpec JSON>'`
//! (o `--runner @spec.json`).
//!
//! Va dentro del mismo ejecutable que la interfaz, pero sigue siendo **un
//! proceso por partida**: el launcher se relanza a sí mismo con `--runner`,
//! y al salir el SO recupera toda la memoria del núcleo (texturas, cachés JIT,
//! fugas) sin tocar la interfaz.

mod frontend;
mod gpu;
mod ipc;
mod logging;
mod stats;
mod watchdog;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use sdl3::audio::{AudioFormat, AudioSpec};
use sdl3::event::Event;
use sdl3::keyboard::Scancode;
use sdl3::pixels::PixelFormat;
use titanyx_input::{Gamepads, MAX_PORTS, window_keyboard_mask};
use titanyx_ipc::{FromRunner, GameSavePaths, LaunchSpec, ToRunner, shm::ShmClient};
use titanyx_libretro::{Core, CoreDirs};

use frontend::{Ports, RunnerFrontend, Shared};

/// Cola de audio máxima: si el núcleo va por delante del altavoz, la cola
/// crecería sin límite (sonido cada vez más retrasado).
const MAX_AUDIO_QUEUE_MS: f64 = 250.0;

/// Pila del hilo de emulación. Windows da 1 MiB al principal y algunos núcleos
/// (RPCS3) necesitan bastante más; solo ocupa RAM la parte que se usa.
const STACK_SIZE: usize = 32 * 1024 * 1024;

/// Punto de entrada del modo runner. `spec` es el argumento que sigue a
/// `--runner`. Devuelve el código de salida del proceso.
///
/// Todo (núcleo, SDL y OpenGL) vive en un único hilo con pila grande.
pub fn entry(spec: Option<String>) -> i32 {
    std::thread::Builder::new()
        .name("emulacion".into())
        .stack_size(STACK_SIZE)
        .spawn(move || run_and_report(spec))
        .map_or(1, |thread| thread.join().unwrap_or(1))
}

fn run_and_report(spec: Option<String>) -> i32 {
    let log_path = logging::init();
    tracing::info!(registro = ?log_path, versión = env!("CARGO_PKG_VERSION"), "runner iniciado");
    match run(spec) {
        Ok(()) => 0,
        Err(error) => {
            // Sin consola en release: el error solo queda en el registro.
            tracing::error!("el runner terminó con error: {error:#}");
            for line in titanyx_libretro::recent_core_logs()
                .iter()
                .rev()
                .take(10)
                .rev()
            {
                tracing::error!(target: "nucleo", "{line}");
            }
            1
        }
    }
}

fn run(spec: Option<String>) -> anyhow::Result<()> {
    let arg = spec.context("falta el LaunchSpec")?;
    // `@ruta.json` lee el spec de un fichero (PowerShell 5.1 rompe las comillas
    // de un JSON pasado como argumento a un ejecutable nativo).
    let arg = match arg.strip_prefix('@') {
        Some(path) => {
            std::fs::read_to_string(path).with_context(|| format!("no se pudo leer {path}"))?
        }
        None => arg,
    };
    let spec = LaunchSpec::from_arg(arg.trim_start_matches('\u{feff}'))?;
    let control = ipc::connect(&spec.socket_name);
    let result = play(&spec, control.as_ref());
    if let (Err(error), Some(control)) = (&result, &control) {
        control.send(&FromRunner::Error(explain_failure(
            error,
            &titanyx_libretro::recent_core_logs(),
        )));
    }
    result
}

/// El motivo que verá el usuario: lo último de lo que se quejó el núcleo dice
/// más que nuestro error.
fn explain_failure(error: &anyhow::Error, core_logs: &[String]) -> String {
    let complaint = core_logs.iter().rev().find(|line| {
        let line = line.to_ascii_lowercase();
        [
            "could not",
            "failed",
            "missing",
            "error",
            "invalid",
            "not found",
        ]
        .iter()
        .any(|word| line.contains(word))
    });
    match complaint {
        Some(line) => format!("No se pudo abrir el juego: {line}"),
        None => format!("No se pudo abrir el juego: {error:#}"),
    }
}

fn play(spec: &LaunchSpec, control: Option<&ipc::Control>) -> anyhow::Result<()> {
    let mut shm = match &spec.shm_path {
        Some(path) => Some(
            ShmClient::open(path)
                .with_context(|| format!("no se pudo abrir SHM {}", path.display()))?,
        ),
        None => None,
    };
    let embedded = shm.is_some();

    // Permitir lectura de mandos físicos incluso cuando la ventana enfocada es Titanyx (modo embebido).
    let _ = sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    let sdl = sdl3::init()?;
    let audio = sdl.audio()?;
    let mut gamepads = Gamepads::new(sdl.gamepad()?, spec.gamepad_maps.clone());

    let shared = Rc::new(RefCell::new(Shared {
        rgba_output: embedded,
        audio_gain: if spec.muted {
            0.0
        } else {
            f32::from(spec.volume_pct.min(100)) / 100.0
        },
        ..Default::default()
    }));
    let ports = Arc::new(Ports::default());
    let core_dirs = CoreDirs {
        system: spec.system_dir.clone(),
        saves: spec.save_dir.clone(),
    };
    std::fs::create_dir_all(&core_dirs.saves)?;

    let mut core = Core::load_with_options(
        &spec.core_path,
        Box::new(RunnerFrontend::new(
            shared.clone(),
            ports.clone(),
            sdl.clone(),
        )),
        &core_dirs,
        &spec.core_options,
    )
    .with_context(|| format!("no se pudo cargar el núcleo {}", spec.core_path.display()))?;
    if spec.rom_path.as_os_str().is_empty() {
        core.start_without_game()
            .context("el núcleo no arranca sin juego")?;
    } else {
        core.load_game(&spec.rom_path)
            .with_context(|| format!("el núcleo rechazó {}", spec.rom_path.display()))?;
    }
    // Mandos ya anunciados al núcleo (ver el bucle principal).
    let mut plugged = [false; MAX_PORTS];

    // Cargar Memory Card / SRAM (.srm/.rtc) y, si el usuario eligió «Continuar», la instantánea automática.
    let save_paths = GameSavePaths::for_rom(&spec.save_dir, &spec.rom_path);
    load_persistent_memory(&mut core, &save_paths);
    let mut pending_resume: Option<Vec<u8>> = if spec.resume_state
        && save_paths.auto_state.is_file()
    {
        match std::fs::read(&save_paths.auto_state) {
            Ok(bytes) if !bytes.is_empty() => {
                if core.load_state(&bytes).is_ok() {
                    tracing::info!(estado = %save_paths.auto_state.display(), "progreso reanudado al iniciar");
                    None
                } else {
                    // Algunos núcleos (p. ej. pcsx_rearmed / fbneo) necesitan 1 frame antes de unserialize.
                    Some(bytes)
                }
            }
            _ => None,
        }
    } else {
        None
    };
    let mut last_srm_hash = core.save_ram().map(fnv1a64);
    let mut last_rtc_hash = core.rtc_ram().map(fnv1a64);
    let mut last_sram_flush = Instant::now();

    let mut av = *core.av_info();
    tracing::info!(
        núcleo = %core.info().name,
        versión = %core.info().version,
        fps = av.timing.fps,
        audio_hz = av.timing.sample_rate,
        base = ?(av.geometry.base_width, av.geometry.base_height),
        máximo = ?(av.geometry.max_width, av.geometry.max_height),
        "juego cargado"
    );
    let heartbeat = watchdog::Heartbeat::new();
    watchdog::spawn(heartbeat.clone(), core.info().name.clone());

    let geometry = av.geometry;
    let mut base_aspect = if geometry.aspect_ratio > 0.1 {
        geometry.aspect_ratio
    } else if geometry.base_height > 0 {
        geometry.base_width as f32 / geometry.base_height as f32
    } else {
        4.0 / 3.0
    };

    // En modo embebido (`shm_path = Some`), NO se abre ventana propia: Titanyx pinta el frame dentro de su pantalla.
    let mut canvas = if !embedded {
        let video = sdl.video()?;
        let mut window = video.window(
            "Titanyx",
            geometry.base_width.max(320) * 3,
            geometry.base_height.max(240) * 3,
        );
        window.position_centered().resizable();
        if spec.fullscreen {
            window.fullscreen();
        }
        Some(window.build()?.into_canvas())
    } else {
        None
    };
    let textures = canvas.as_ref().map(|c| c.texture_creator());
    let mut texture_size = (geometry.max_width.max(1), geometry.max_height.max(1));
    let mut texture = match textures.as_ref() {
        Some(tc) => Some(tc.create_texture_streaming(
            PixelFormat::XRGB8888,
            texture_size.0,
            texture_size.1,
        )?),
        None => None,
    };

    // SDL3 remuestrea de la frecuencia del núcleo a la del dispositivo.
    let open_audio = |sample_rate: f64| -> anyhow::Result<_> {
        let core_audio = AudioSpec {
            freq: Some(sample_rate.round() as i32),
            channels: Some(2),
            format: Some(AudioFormat::S16LE),
        };
        let stream = audio
            .default_playback_device()
            .open_device_stream(Some(&core_audio))?;
        stream.resume()?;
        Ok(stream)
    };
    shared.borrow_mut().audio = Some(open_audio(av.timing.sample_rate)?);

    if let Some(control) = &control {
        control.send(&FromRunner::Started {
            core: core.info().name.clone(),
            fps: av.timing.fps,
        });
        // Avisos del núcleo que explican cuelgues posteriores: mejor contarlos
        // en la interfaz que dejarlos solo en el registro.
        if let Some(warning) = known_core_warning(&titanyx_libretro::recent_core_logs()) {
            tracing::warn!("{warning}");
            control.send(&FromRunner::Error(warning.to_owned()));
        }
    }

    let mut frame_time = Duration::from_secs_f64(1.0 / av.timing.fps.max(1.0));
    let mut events = sdl.event_pump()?;
    let mut paused = false;
    let mut next_frame = Instant::now();
    let mut sample_rate = av.timing.sample_rate;
    let mut stats = stats::FrameStats::new(av.timing.fps);
    let mut title_reset_at: Option<Instant> = None;
    let mut frames_run: u64 = 0;
    let mut fps_window_start = Instant::now();
    let mut fps_window_frames: u32 = 0;
    let mut live_fps: f32 = av.timing.fps as f32;
    // Solo para pruebas automáticas: cerrar tras N segundos.
    let exit_after = std::env::var("TITANYX_EXIT_AFTER_SECS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|secs| Instant::now() + Duration::from_secs_f64(secs));

    'main: loop {
        if title_reset_at.is_some_and(|until| Instant::now() >= until) {
            if let Some(canvas) = canvas.as_mut() {
                let _ = canvas.window_mut().set_title("Titanyx");
            }
            title_reset_at = None;
        }

        for event in events.poll_iter() {
            match event {
                Event::Quit { .. } => break 'main,
                Event::KeyDown {
                    scancode: Some(Scancode::Escape),
                    ..
                } if !embedded => break 'main,
                Event::KeyDown {
                    scancode: Some(Scancode::F5),
                    repeat: false,
                    ..
                } if !embedded => {
                    let path = save_paths.slot(1);
                    let result = core
                        .save_state()
                        .map_err(|e| e.to_string())
                        .and_then(|state| write_atomic(&path, &state).map_err(|e| e.to_string()));
                    match result {
                        Ok(()) => {
                            if let Some(canvas) = canvas.as_mut() {
                                let _ = canvas
                                    .window_mut()
                                    .set_title("Titanyx · Progreso guardado (F5)");
                            }
                            title_reset_at = Some(Instant::now() + Duration::from_millis(2500));
                            if let Some(control) = &control {
                                control.send(&FromRunner::StateSaved { slot: 1 });
                            }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "fallo al guardar estado rápido F5");
                            if let Some(control) = &control {
                                control.send(&FromRunner::Error(format!(
                                    "no se pudo guardar el progreso: {error}"
                                )));
                            }
                        }
                    }
                }
                Event::KeyDown {
                    scancode: Some(Scancode::F7),
                    repeat: false,
                    ..
                } if !embedded => {
                    let path = save_paths.slot(1);
                    let result = std::fs::read(&path)
                        .map_err(|_| {
                            "aún no hay un estado rápido guardado (pulsa F5 primero)".to_owned()
                        })
                        .and_then(|state| core.load_state(&state).map_err(|e| e.to_string()));
                    match result {
                        Ok(()) => {
                            if let Some(canvas) = canvas.as_mut() {
                                let _ = canvas
                                    .window_mut()
                                    .set_title("Titanyx · Progreso cargado (F7)");
                            }
                            title_reset_at = Some(Instant::now() + Duration::from_millis(2500));
                            if let Some(control) = &control {
                                control.send(&FromRunner::StateLoaded { slot: 1 });
                            }
                        }
                        Err(error) => {
                            if let Some(control) = &control {
                                control.send(&FromRunner::Error(error));
                            }
                        }
                    }
                }
                Event::GamepadAdded { which, .. } => gamepads.on_added(which),
                Event::GamepadRemoved { which, .. } => gamepads.on_removed(which),
                _ => {}
            }
        }

        if let Some(control) = &control {
            while let Some(message) = control.try_recv() {
                match message {
                    ToRunner::Quit => break 'main,
                    ToRunner::Pause => {
                        paused = true;
                        gamepads.set_rumble(Default::default());
                        heartbeat.set_idle(true);
                    }
                    ToRunner::Resume => {
                        paused = false;
                        heartbeat.set_idle(false);
                    }
                    ToRunner::Reset => core.reset(),
                    // Un fallo al guardar o cargar se comunica; nunca cierra la partida.
                    ToRunner::SaveState { slot } => {
                        let path = save_paths.slot(slot);
                        let result =
                            core.save_state()
                                .map_err(|e| e.to_string())
                                .and_then(|state| {
                                    write_atomic(&path, &state).map_err(|e| e.to_string())
                                });
                        match result {
                            Ok(()) => control.send(&FromRunner::StateSaved { slot }),
                            Err(error) => control.send(&FromRunner::Error(format!(
                                "no se pudo guardar la ranura {slot}: {error}"
                            ))),
                        }
                    }
                    ToRunner::LoadState { slot } => {
                        let path = save_paths.slot(slot);
                        let result = std::fs::read(&path)
                            .map_err(|_| format!("la ranura {slot} está vacía"))
                            .and_then(|state| core.load_state(&state).map_err(|e| e.to_string()));
                        match result {
                            Ok(()) => control.send(&FromRunner::StateLoaded { slot }),
                            Err(error) => control.send(&FromRunner::Error(error)),
                        }
                    }
                }
            }
        }

        // El núcleo ve un mando en el puerto 1 y en el de cada jugador que
        // tenga mando o teclas, también si se conecta a media partida. No más:
        // algunos juegos cambian de modo al ver cuatro mandos.
        if let Some(device) = spec.port_device {
            for (port, plugged) in plugged.iter_mut().enumerate() {
                let playing =
                    port == 0 || spec.keyboard_players[port] || gamepads.is_connected(port);
                if playing && !*plugged {
                    core.set_port_device(port as u32, device);
                    *plugged = true;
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

        let keyboard = match &shm {
            Some(client) => client.keyboard(),
            // Modo ventana independiente: el teclado es el mando del puerto 0.
            None => [window_keyboard_mask(&events.keyboard_state()), 0, 0, 0],
        };
        ports.set(gamepads.snapshot(keyboard));
        gamepads.set_rumble(ports.rumble());
        if let Some(client) = &shm {
            shared.borrow_mut().audio_gain = client.audio_gain();
        }
        let work_start = Instant::now();
        core.run_frame();
        if shared.borrow().shutdown {
            tracing::info!("el núcleo cerró la partida");
            break 'main;
        }
        let av_change = shared.borrow_mut().av_change.take();
        if let Some(info) = av_change {
            tracing::info!(
                fps = info.timing.fps,
                audio_hz = info.timing.sample_rate,
                "el juego cambió de modo de vídeo"
            );
            frame_time = Duration::from_secs_f64(1.0 / info.timing.fps.max(1.0));
            stats.set_target(info.timing.fps);
            if info.timing.sample_rate != av.timing.sample_rate {
                shared.borrow_mut().audio = Some(open_audio(info.timing.sample_rate)?);
                sample_rate = info.timing.sample_rate;
            }
            if info.geometry.aspect_ratio > 0.1 {
                base_aspect = info.geometry.aspect_ratio;
            }
            av = info;
        }
        frames_run += 1;
        fps_window_frames += 1;
        let fps_elapsed = fps_window_start.elapsed().as_secs_f32();
        if fps_elapsed >= 0.5 {
            live_fps = fps_window_frames as f32 / fps_elapsed;
            fps_window_frames = 0;
            fps_window_start = Instant::now();
        }
        heartbeat.beat();

        if frames_run == 1
            && let Some(bytes) = pending_resume.take()
        {
            if core.load_state(&bytes).is_ok() {
                tracing::info!(estado = %save_paths.auto_state.display(), "progreso reanudado tras el primer frame");
            } else {
                tracing::warn!(
                    "el núcleo no aceptó el estado automático guardado; se arranca desde el inicio"
                );
            }
        }

        // Volcado periódico de Memory Card / SRAM cada 5 s solo si hubo cambios.
        if last_sram_flush.elapsed() >= Duration::from_secs(5) {
            flush_persistent_memory(
                &core,
                &save_paths,
                &mut last_srm_hash,
                &mut last_rtc_hash,
                false,
            );
            last_sram_flush = Instant::now();
        }

        {
            let shared = shared.borrow();
            if let Some((width, height)) = shared.frame_size {
                let mut aspect = shared.aspect_override.unwrap_or(base_aspect);
                if (shared.rotation == 1 || shared.rotation == 3) && aspect > 1.0 {
                    aspect = 1.0 / aspect;
                }
                if let Some(ref mut client) = shm {
                    client.publish_frame(&shared.frame, width, height, aspect, live_fps);
                } else if let (Some(canvas), Some(tc), Some(tex)) =
                    (canvas.as_mut(), textures.as_ref(), texture.as_mut())
                {
                    if width > texture_size.0 || height > texture_size.1 {
                        texture_size = (width.max(texture_size.0), height.max(texture_size.1));
                        tracing::info!(
                            ancho = texture_size.0,
                            alto = texture_size.1,
                            "resolución mayor: se agranda la textura"
                        );
                        *tex = tc.create_texture_streaming(
                            PixelFormat::XRGB8888,
                            texture_size.0,
                            texture_size.1,
                        )?;
                    }
                    let src = sdl3::rect::Rect::new(0, 0, width, height);
                    tex.update(src, &shared.frame, width as usize * 4)?;
                    canvas.clear();
                    canvas.copy(tex, src, None)?;
                    canvas.present();
                }
            }
        }

        let (queued, duplicates) = {
            let mut shared = shared.borrow_mut();
            let queued = shared
                .audio
                .as_ref()
                .and_then(|a| a.queued_bytes().ok())
                .unwrap_or(0);
            let queued_ms = f64::from(queued) / (sample_rate * 4.0) * 1000.0;
            if queued_ms > MAX_AUDIO_QUEUE_MS
                && let Some(audio) = shared.audio.as_ref()
            {
                tracing::debug!(cola_ms = queued_ms, "cola de audio desbordada: se vacía");
                let _ = audio.clear();
            }
            (queued, std::mem::take(&mut shared.duplicate_frames))
        };
        stats.frame_done(work_start.elapsed(), queued, sample_rate, duplicates);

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

    // Guardar Memory Card / SRAM (.srm/.rtc) e instantánea automática al cerrar la partida.
    flush_persistent_memory(
        &core,
        &save_paths,
        &mut last_srm_hash,
        &mut last_rtc_hash,
        true,
    );
    let save_auto = shm
        .as_ref()
        .map_or(spec.auto_save_on_exit, ShmClient::auto_save_on_exit);
    if save_auto
        && frames_run > 5
        && let Ok(state) = core.save_state()
        && !state.is_empty()
    {
        if let Err(error) = write_atomic(&save_paths.auto_state, &state) {
            tracing::warn!(%error, "no se pudo guardar la instantánea automática al salir");
        } else {
            tracing::info!(bytes = state.len(), archivo = %save_paths.auto_state.display(), "instantánea automática guardada");
        }
    }

    stats.report();
    drop(core);
    if let Some(control) = &control {
        control.send(&FromRunner::Exited);
    }
    Ok(())
}

fn load_persistent_memory(core: &mut Core, paths: &GameSavePaths) {
    if let Ok(data) = std::fs::read(&paths.srm)
        && !data.is_empty()
    {
        if core.load_save_ram(&data) {
            tracing::info!(bytes = data.len(), archivo = %paths.srm.display(), "partida guardada (.srm) cargada");
        }
    }
    if let Ok(data) = std::fs::read(&paths.rtc)
        && !data.is_empty()
    {
        let _ = core.load_rtc_ram(&data);
    }
}

fn flush_persistent_memory(
    core: &Core,
    paths: &GameSavePaths,
    last_srm_hash: &mut Option<u64>,
    last_rtc_hash: &mut Option<u64>,
    force: bool,
) {
    if let Some(sram) = core.save_ram()
        && !sram.is_empty()
    {
        let hash = fnv1a64(sram);
        let non_zero = sram.iter().any(|&b| b != 0 && b != 0xFF);
        let changed = *last_srm_hash != Some(hash);
        if (changed && non_zero) || (force && non_zero && !paths.srm.exists()) || (force && changed)
        {
            match write_atomic(&paths.srm, sram) {
                Ok(()) => {
                    *last_srm_hash = Some(hash);
                    tracing::info!(bytes = sram.len(), archivo = %paths.srm.display(), "progreso (.srm) guardado en disco");
                }
                Err(error) => tracing::warn!(%error, "no se pudo escribir .srm"),
            }
        }
    }
    if let Some(rtc) = core.rtc_ram()
        && !rtc.is_empty()
    {
        let hash = fnv1a64(rtc);
        if *last_rtc_hash != Some(hash) || (force && !paths.rtc.exists()) {
            if write_atomic(&paths.rtc, rtc).is_ok() {
                *last_rtc_hash = Some(hash);
            }
        }
    }
}

fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("titanyx_saving");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(&tmp, path)
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Traduce mensajes conocidos del núcleo a un aviso comprensible.
fn known_core_warning(core_logs: &[String]) -> Option<&'static str> {
    let has = |needle: &str| core_logs.iter().any(|line| line.contains(needle));
    if has("LibCrypt game detected with missing SBI") {
        return Some(
            "Este juego PAL tiene protección LibCrypt y falta su archivo .sbi: se colgará al empezar a jugar. \
             Pon el .sbi de tu disco junto al .cue (mismo nombre) o usa la versión NTSC del juego.",
        );
    }
    if has("Romset is unknown") || has("Required files are missing") || has("NOT FOUND") {
        return Some(
            "Este romset Arcade no coincide con el motor actual o le falta una BIOS/padre. Prueba cambiar de motor en el selector del juego.",
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{explain_failure, fnv1a64, known_core_warning, write_atomic};

    #[test]
    fn failures_quote_the_core_when_it_complained() {
        let error = anyhow::anyhow!("el núcleo rechazó juego.iso");
        let logs = [
            "GameDB: 12807 games".to_owned(),
            "Could not open the disc".to_owned(),
            "Shutting down".to_owned(),
        ];
        assert_eq!(
            explain_failure(&error, &logs),
            "No se pudo abrir el juego: Could not open the disc"
        );
        assert!(explain_failure(&error, &logs[..1]).ends_with("el núcleo rechazó juego.iso"));
    }

    #[test]
    fn detects_missing_libcrypt_subchannel() {
        let logs = vec!["LibCrypt game detected with missing SBI/subchannel".to_owned()];
        assert!(known_core_warning(&logs).is_some_and(|w| w.contains(".sbi")));
        assert!(known_core_warning(&["HLE BIOS initialized.".to_owned()]).is_none());
    }

    #[test]
    fn writes_save_files_atomically_and_detects_changes() {
        let tmp = std::env::temp_dir().join(format!("titanyx-save-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let file = tmp.join("CTR.srm");
        write_atomic(&file, b"SLOT1-DATA-A").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"SLOT1-DATA-A");
        write_atomic(&file, b"SLOT1-DATA-B").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"SLOT1-DATA-B");
        assert_ne!(fnv1a64(b"SLOT1-DATA-A"), fnv1a64(b"SLOT1-DATA-B"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
