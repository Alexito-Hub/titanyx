//! Una partida en curso: el proceso runner, su vigilante y el extremo
//! receptor del socket IPC.
//!
//! Hilos por sesión, ambos dormidos casi siempre:
//! - `game-watch`: sondea `try_wait` cada 250 ms y avisa al terminar.
//! - `ipc-server`: acepta la conexión del runner y reenvía sus mensajes.
//!
//! `notify` se invoca tras cada evento; la UI lo usa para despertar su
//! repintado (egui es reactivo y no repinta solo).

use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use interprocess::local_socket::{
    Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use titanyx_ipc::controls::{GamepadMap, MAX_PLAYERS, default_gamepad_maps};
use titanyx_ipc::{FromRunner, LaunchSpec, ToRunner, shm::ShmHost};

use crate::options::{GraphicsPrefs, core_options};
use crate::{Paths, System, core_filename, ps2, ps3};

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
    Spawn {
        program: String,
        source: std::io::Error,
    },
    #[error("no se pudo crear el socket IPC: {0}")]
    Ipc(std::io::Error),
    /// PS2 sin BIOS: la aporta el usuario y se copia a esta carpeta.
    #[error("PS2 necesita la BIOS de tu consola")]
    MissingBios(std::path::PathBuf),
    /// PS3 sin firmware oficial instalado todavía.
    #[error("PS3 necesita instalar el firmware oficial PS3UPDAT.PUP")]
    MissingPs3Firmware,
}

#[derive(Debug)]
pub struct GameSession {
    pub system: System,
    pub pid: u32,
    pub shm: Option<ShmHost>,
    child: Arc<Mutex<Child>>,
    control: Arc<OnceLock<Arc<Stream>>>,
    events: Receiver<SessionEvent>,
}

impl GameSession {
    pub fn try_event(&self) -> Option<SessionEvent> {
        self.events.try_recv().ok()
    }

    pub fn is_embedded_shm(&self) -> bool {
        self.shm.is_some()
    }

    /// Solo tiene efecto cuando el runner ya se ha conectado.
    pub fn send(&self, message: &ToRunner) -> bool {
        let Some(stream) = self.control.get() else {
            return false;
        };
        titanyx_ipc::send(&mut &**stream, message).is_ok()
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

    /// Fuerza el cierre del proceso si no respondió a `WM_CLOSE`.
    pub fn force_kill(&self) {
        let mut child = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
    }
}

/// Opciones completas de lanzamiento (embebido, audio, autoguardado y perfiles por sistema).
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub resume_state: bool,
    pub embedded: bool,
    pub auto_save_on_exit: bool,
    pub volume_pct: u8,
    pub muted: bool,
    pub graphics: GraphicsPrefs,
    /// Núcleo libretro específico elegido o auditado (p. ej. `fbneo`, `mame2003_plus`, `mame`).
    pub core_override: Option<String>,
    /// Opciones libretro pre-inyectadas para el núcleo activo.
    pub core_options: Vec<(String, String)>,
    /// Botones del mando de cada jugador para esta consola (núcleos libretro).
    pub gamepad_maps: Vec<GamepadMap>,
    /// Jugadores con teclas asignadas.
    pub keyboard_players: [bool; MAX_PLAYERS],
    /// Mando que se conecta a la consola, si se puede elegir (Wii).
    pub port_device: Option<u32>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            resume_state: false,
            embedded: true,
            auto_save_on_exit: true,
            volume_pct: 100,
            muted: false,
            graphics: GraphicsPrefs {
                scale: 1,
                widescreen: false,
                spanish: true,
            },
            core_override: None,
            core_options: Vec::new(),
            gamepad_maps: default_gamepad_maps(),
            keyboard_players: [true, false, false, false],
            port_device: None,
        }
    }
}

/// Comprueba lo que la consola necesita y lanza el juego.
pub fn launch(
    system: System,
    rom: &Path,
    paths: &Paths,
    options: &LaunchOptions,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    let core = options.core_override.as_deref().unwrap_or(system.core());
    let core_path = paths.cores_dir.join(core_filename(core));
    if !core_path.exists() {
        return Err(LaunchError::MissingCore(core_path));
    }
    let bios = match system {
        System::Ps2 => Some(prepare_ps2_bios(paths, options.graphics.spanish)?),
        System::Ps3 if !ps3::has_firmware(&paths.emulators_dir) => {
            return Err(LaunchError::MissingPs3Firmware);
        }
        _ => None,
    };
    let mut settings = core_options(system, options.graphics, bios.as_deref());
    settings.extend(options.core_options.iter().cloned());
    let runner = RunnerLaunch {
        core_path: &core_path,
        rom,
        save_dir: paths.saves_dir.join(core),
        fullscreen: !options.embedded,
        resume_state: options.resume_state,
        embedded: options.embedded,
        auto_save_on_exit: options.auto_save_on_exit,
        volume_pct: options.volume_pct,
        muted: options.muted,
        core_options: settings,
        gamepad_maps: options.gamepad_maps.clone(),
        keyboard_players: options.keyboard_players,
        port_device: options.port_device.or(system.port_device()),
    };
    launch_runner(system, &runner, paths, notify)
}

/// Localiza la BIOS (o importa una que ya hubiera en el equipo) y le pone el
/// idioma elegido. Devuelve su nombre de fichero.
fn prepare_ps2_bios(paths: &Paths, spanish: bool) -> Result<String, LaunchError> {
    let dir = ps2::bios_dir(&paths.emulators_dir);
    let Some(bios) =
        ps2::find_bios(&dir).or_else(|| ps2::try_import_existing_bios(&dir, &paths.system_dir))
    else {
        return Err(LaunchError::MissingBios(dir));
    };
    if let Err(error) = ps2::ensure_bios_language(&dir, &bios, spanish) {
        tracing::warn!(%error, "no se pudo ajustar el idioma de la consola PS2");
    }
    Ok(bios)
}

/// Parámetros de una partida en `titanyx-runner`.
#[derive(Debug)]
pub struct RunnerLaunch<'a> {
    pub core_path: &'a Path,
    pub rom: &'a Path,
    pub save_dir: std::path::PathBuf,
    pub fullscreen: bool,
    pub resume_state: bool,
    pub embedded: bool,
    pub auto_save_on_exit: bool,
    pub volume_pct: u8,
    pub muted: bool,
    pub core_options: Vec<(String, String)>,
    pub gamepad_maps: Vec<GamepadMap>,
    pub keyboard_players: [bool; MAX_PLAYERS],
    pub port_device: Option<u32>,
}

/// Lanza el runner con un núcleo concreto y abre el canal IPC.
/// `launch` la usa con el núcleo del sistema; los tests, con el de prueba.
pub fn launch_runner(
    system: System,
    runner: &RunnerLaunch<'_>,
    paths: &Paths,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    let (tx, events) = crossbeam_channel::unbounded();
    let control = Arc::new(OnceLock::new());
    let socket_id = format!(
        "{}-{}",
        std::process::id(),
        SESSION_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    // El listener existe ANTES de lanzar el runner: no hay carrera.
    let listener = ListenerOptions::new()
        .name(titanyx_ipc::socket_name(&socket_id).map_err(LaunchError::Ipc)?)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()
        .map_err(LaunchError::Ipc)?;

    let shm = if runner.embedded {
        let shm_path = std::env::temp_dir().join(format!("titanyx-fb-{socket_id}.shm"));
        Some(
            ShmHost::create(
                shm_path,
                runner.volume_pct,
                runner.muted,
                runner.auto_save_on_exit,
            )
            .map_err(LaunchError::Ipc)?,
        )
    } else {
        None
    };

    let spec = LaunchSpec {
        core_path: runner.core_path.to_path_buf(),
        rom_path: runner.rom.to_path_buf(),
        system_dir: paths.core_system_dir(system).to_path_buf(),
        save_dir: runner.save_dir.clone(),
        socket_name: socket_id,
        fullscreen: runner.fullscreen,
        resume_state: runner.resume_state,
        shm_path: shm.as_ref().map(|s| s.path().to_path_buf()),
        auto_save_on_exit: runner.auto_save_on_exit,
        volume_pct: runner.volume_pct,
        muted: runner.muted,
        core_options: runner.core_options.clone(),
        gamepad_maps: runner.gamepad_maps.clone(),
        port_device: runner.port_device,
        keyboard_players: runner.keyboard_players,
    };
    // `runner_exe` es titanyx.exe: `--runner` lo pone en modo partida.
    let child = spawn(
        Command::new(&paths.runner_exe)
            .arg("--runner")
            .arg(spec.to_arg()),
    )?;
    let pid = child.id();
    let child = Arc::new(Mutex::new(child));
    let exited = Arc::new(AtomicBool::new(false));
    spawn_ipc_server(
        listener,
        control.clone(),
        exited.clone(),
        tx.clone(),
        notify.clone(),
    );
    spawn_watcher(child.clone(), exited, tx, notify);
    Ok(GameSession {
        system,
        pid,
        shm,
        child,
        control,
        events,
    })
}

fn spawn(command: &mut Command) -> Result<Child, LaunchError> {
    // El hijo no hereda la consola del launcher: si esa salida fuera un canal
    // que nadie lee, se llenaría y el juego se bloquearía al escribir un log.
    // El runner escribe su propio registro en data/logs/runner.log.
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map_err(|source| LaunchError::Spawn {
        program: command.get_program().to_string_lossy().into_owned(),
        source,
    })
}

fn spawn_watcher(
    child: Arc<Mutex<Child>>,
    exited: Arc<AtomicBool>,
    tx: Sender<SessionEvent>,
    notify: Notify,
) {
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
            exited.store(true, Ordering::Release);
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
            let Some(stream) = accept_runner(&listener, &exited) else {
                return;
            };
            drop(listener);
            let stream = Arc::new(stream);
            let _ = control.set(stream.clone());

            let mut buffer = Vec::new();
            while let Ok(message) = titanyx_ipc::receive::<FromRunner>(&mut &*stream, &mut buffer) {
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
