//! Una partida en curso: el proceso hijo, su vigilante y (para el runner)
//! el extremo receptor del socket IPC.
//!
//! Hilos por sesión, ambos dormidos casi siempre:
//! - `game-watch`: sondea `try_wait` cada 250 ms y avisa al terminar.
//! - `ipc-server`: acepta la conexión del runner y reenvía sus mensajes.
//!
//! `notify` se invoca tras cada evento; la UI lo usa para despertar su
//! repintado (egui es reactivo y no repinta solo).

use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use auralix_ipc::{FromRunner, LaunchSpec, ToRunner};
use crossbeam_channel::{Receiver, Sender};
use interprocess::local_socket::{Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*};

use crate::{Backend, EmulatorsConfig, Emulator, Paths, System, controllers, core_filename, pcsx2};

const WATCH_INTERVAL: Duration = Duration::from_millis(250);
const ACCEPT_INTERVAL: Duration = Duration::from_millis(50);
/// Tiempo máximo para que el runner cargue el núcleo y se conecte.
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(20);

static SESSION_COUNTER: AtomicU32 = AtomicU32::new(0);

pub type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum SessionEvent {
    Runner(FromRunner),
    /// El proceso terminó. `None` si no se pudo obtener el código.
    Exited(Option<ExitStatus>),
}

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("núcleo no instalado: {0}")]
    MissingCore(std::path::PathBuf),
    #[error("no se pudo iniciar {program}: {source}")]
    Spawn { program: String, source: std::io::Error },
    #[error("no se pudo crear el socket IPC: {0}")]
    Ipc(std::io::Error),
}

#[derive(Debug)]
pub struct GameSession {
    pub system: System,
    child: Arc<Mutex<Child>>,
    control: Arc<OnceLock<Arc<Stream>>>,
    events: Receiver<SessionEvent>,
}

impl GameSession {
    pub fn try_event(&self) -> Option<SessionEvent> {
        self.events.try_recv().ok()
    }

    /// Solo tiene efecto con el runner libretro y tras su conexión.
    pub fn send(&self, message: &ToRunner) -> bool {
        let Some(stream) = self.control.get() else { return false };
        auralix_ipc::send(&mut &**stream, message).is_ok()
    }

    /// Cierre ordenado si hay IPC; si no, termina el proceso.
    pub fn stop(&self) {
        if !self.send(&ToRunner::Quit) {
            let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(error) = child.kill() {
                tracing::warn!(%error, "no se pudo terminar el emulador");
            }
        }
    }
}

pub fn launch(
    system: System,
    rom: &Path,
    paths: &Paths,
    config: &EmulatorsConfig,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    match system.backend() {
        Backend::Libretro { core } => {
            let core_path = paths.cores_dir.join(core_filename(core));
            if !core_path.exists() {
                return Err(LaunchError::MissingCore(core_path));
            }
            let runner = RunnerLaunch {
                core_path: &core_path,
                rom,
                save_dir: paths.saves_dir.join(core),
                fullscreen: true,
            };
            launch_runner(system, &runner, paths, notify)
        }
        Backend::Standalone(emulator) => launch_standalone(system, emulator, rom, paths, config, notify),
    }
}

/// Parámetros de una partida en `auralix-runner`.
#[derive(Debug)]
pub struct RunnerLaunch<'a> {
    pub core_path: &'a Path,
    pub rom: &'a Path,
    pub save_dir: std::path::PathBuf,
    pub fullscreen: bool,
}

/// Lanza el runner con un núcleo concreto y abre el canal IPC.
/// `launch` la usa con el núcleo del sistema; los tests, con el núcleo de prueba.
pub fn launch_runner(
    system: System,
    runner: &RunnerLaunch<'_>,
    paths: &Paths,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    let (tx, events) = crossbeam_channel::unbounded();
    let control = Arc::new(OnceLock::new());
    let socket_id = format!("{}-{}", std::process::id(), SESSION_COUNTER.fetch_add(1, Ordering::Relaxed));
    // El listener existe ANTES de lanzar el runner: no hay carrera.
    let listener = ListenerOptions::new()
        .name(auralix_ipc::socket_name(&socket_id).map_err(LaunchError::Ipc)?)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()
        .map_err(LaunchError::Ipc)?;

    let spec = LaunchSpec {
        core_path: runner.core_path.to_path_buf(),
        rom_path: runner.rom.to_path_buf(),
        system_dir: paths.system_dir.clone(),
        save_dir: runner.save_dir.clone(),
        socket_name: socket_id,
        fullscreen: runner.fullscreen,
    };
    let child = spawn(Command::new(&paths.runner_exe).arg(spec.to_arg()))?;
    let child = Arc::new(Mutex::new(child));
    let exited = Arc::new(AtomicBool::new(false));
    spawn_ipc_server(listener, control.clone(), exited.clone(), tx.clone(), notify.clone());
    spawn_watcher(child.clone(), Some(exited), tx, notify);
    Ok(GameSession { system, child, control, events })
}

fn launch_standalone(
    system: System,
    emulator: Emulator,
    rom: &Path,
    paths: &Paths,
    config: &EmulatorsConfig,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    let launch = config.get(emulator);
    let program = resolve_program(system, &launch.program, paths);
    if emulator == Emulator::Pcsx2 && config.pcsx2.manage_controllers {
        prepare_pcsx2(config, &program);
    }
    let mut command = Command::new(&program);
    command.args(launch.args_for(rom));
    if let Some(dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        // Algunos emuladores buscan sus recursos junto al ejecutable.
        command.current_dir(dir);
    }
    tracing::info!(?emulator, program = %program.display(), "lanzando emulador standalone");
    let (tx, events) = crossbeam_channel::unbounded();
    let child = Arc::new(Mutex::new(spawn(&mut command)?));
    spawn_watcher(child.clone(), None, tx, notify);
    Ok(GameSession { system, child, control: Arc::new(OnceLock::new()), events })
}

fn spawn(command: &mut Command) -> Result<Child, LaunchError> {
    command.spawn().map_err(|source| LaunchError::Spawn {
        program: command.get_program().to_string_lossy().into_owned(),
        source,
    })
}

/// Fallos aquí no impiden jugar: PCSX2 conserva su configuración anterior.
/// Una ruta explícita en `emulators.toml` manda; si solo hay un nombre
/// (valor por defecto), se usa la copia instalada por Auralix.
fn resolve_program(system: System, configured: &Path, paths: &Paths) -> std::path::PathBuf {
    let is_bare_name = configured.parent().is_none_or(|p| p.as_os_str().is_empty());
    if is_bare_name && let Some(installed) = paths.install_dirs().installed(system.package()) {
        return installed;
    }
    configured.to_path_buf()
}

fn prepare_pcsx2(config: &EmulatorsConfig, program: &Path) {
    let pads = controllers::detect();
    if pads.is_empty() {
        tracing::info!("sin mandos conectados: no se toca la configuración de PCSX2");
        return;
    }
    let Some(inis) = pcsx2::inis_dir(&config.pcsx2, program) else {
        tracing::warn!("no se encontró la carpeta inis de PCSX2");
        return;
    };
    match pcsx2::write_controller_config(&inis, &pads) {
        Ok(()) => tracing::info!(pads = pads.len(), "mandos configurados en PCSX2"),
        Err(error) => tracing::warn!(%error, "no se pudo actualizar PCSX2.ini"),
    }
}

fn spawn_watcher(child: Arc<Mutex<Child>>, exited: Option<Arc<AtomicBool>>, tx: Sender<SessionEvent>, notify: Notify) {
    let result = std::thread::Builder::new()
        .name("game-watch".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let status = loop {
                // El lock se suelta en cada vuelta para que `stop()` pueda matar el proceso.
                let polled = child.lock().unwrap_or_else(|e| e.into_inner()).try_wait();
                match polled {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => std::thread::sleep(WATCH_INTERVAL),
                    Err(error) => {
                        tracing::warn!(%error, "no se pudo consultar el proceso");
                        break None;
                    }
                }
            };
            if let Some(exited) = exited {
                exited.store(true, Ordering::Release);
            }
            let _ = tx.send(SessionEvent::Exited(status));
            notify();
        });
    if let Err(error) = result {
        tracing::error!(%error, "no se pudo crear el hilo vigilante");
    }
}

fn spawn_ipc_server(
    listener: Listener,
    control: Arc<OnceLock<Arc<Stream>>>,
    exited: Arc<AtomicBool>,
    tx: Sender<SessionEvent>,
    notify: Notify,
) {
    let result = std::thread::Builder::new()
        .name("ipc-server".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let Some(stream) = accept_runner(&listener, &exited) else { return };
            drop(listener);
            let stream = Arc::new(stream);
            let _ = control.set(stream.clone());

            let mut buffer = Vec::new();
            while let Ok(message) = auralix_ipc::receive::<FromRunner>(&mut &*stream, &mut buffer) {
                if tx.send(SessionEvent::Runner(message)).is_err() {
                    break;
                }
                notify();
            }
        });
    if let Err(error) = result {
        tracing::error!(%error, "no se pudo crear el hilo IPC");
    }
}

/// `accept` no bloqueante con sondeo: el hilo nunca queda colgado si el
/// runner muere antes de conectarse.
fn accept_runner(listener: &Listener, exited: &AtomicBool) -> Option<Stream> {
    let deadline = Instant::now() + ACCEPT_TIMEOUT;
    loop {
        match listener.accept() {
            Ok(stream) => {
                if let Err(error) = stream.set_nonblocking(false) {
                    tracing::warn!(%error, "no se pudo poner el stream en modo bloqueante");
                    return None;
                }
                return Some(stream);
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if exited.load(Ordering::Acquire) || Instant::now() > deadline {
                    tracing::warn!("el runner no se conectó al launcher");
                    return None;
                }
                std::thread::sleep(ACCEPT_INTERVAL);
            }
            Err(error) => {
                tracing::warn!(%error, "fallo aceptando la conexión del runner");
                return None;
            }
        }
    }
}
