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
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use titanyx_ipc::{FromRunner, LaunchSpec, ToRunner, shm::ShmHost};
use crossbeam_channel::{Receiver, Sender};
use interprocess::local_socket::{Listener, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*};

use crate::{Backend, EmulatorsConfig, Emulator, Paths, System, controllers, core_filename, pcsx2, rpcs3, shadps4};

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
    /// PS2 sin BIOS: la aporta el usuario y se copia a esta carpeta.
    #[error("PS2 necesita la BIOS de tu consola")]
    MissingBios(std::path::PathBuf),
    /// PS3 sin firmware oficial instalado todavía.
    #[error("PS3 necesita instalar el firmware oficial PS3UPDAT.PUP")]
    MissingPs3Firmware,
    /// Imagen ISO de PS3 cifrada o inválida.
    #[error("{0}")]
    InvalidPs3Iso(String),
}

#[derive(Debug)]
pub struct GameSession {
    pub system: System,
    pub pid: u32,
    pub shm: Option<ShmHost>,
    child: Arc<Mutex<Child>>,
    control: Arc<OnceLock<Arc<Stream>>>,
    events: Receiver<SessionEvent>,
    mounted_iso: Option<std::path::PathBuf>,
}

impl Drop for GameSession {
    fn drop(&mut self) {
        if let Some(iso) = self.mounted_iso.take() {
            rpcs3::dismount_ps3_iso(&iso);
        }
    }
}

impl GameSession {
    pub fn try_event(&self) -> Option<SessionEvent> {
        self.events.try_recv().ok()
    }

    pub fn is_embedded_shm(&self) -> bool {
        self.shm.is_some()
    }

    /// Solo tiene efecto con el runner libretro y tras su conexión.
    pub fn send(&self, message: &ToRunner) -> bool {
        let Some(stream) = self.control.get() else { return false };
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
    pub language_spanish: bool,
    /// Núcleo libretro específico elegido o auditado (p. ej. `fbneo`, `mame2003_plus`, `mame`).
    pub core_override: Option<String>,
    /// Opciones libretro pre-inyectadas para el núcleo activo.
    pub core_options: Vec<(String, String)>,
    pub game_serial: Option<String>,
    pub pcsx2_perf: Option<pcsx2::Pcsx2PerformanceConfig>,
    pub rpcs3_perf: Option<rpcs3::Rpcs3PerformanceConfig>,
    pub shadps4_perf: Option<shadps4::ShadPs4PerformanceConfig>,
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            resume_state: false,
            embedded: true,
            auto_save_on_exit: true,
            volume_pct: 100,
            muted: false,
            language_spanish: true,
            core_override: None,
            core_options: Vec::new(),
            game_serial: None,
            pcsx2_perf: Some(pcsx2::Pcsx2PerformanceConfig::default()),
            rpcs3_perf: Some(rpcs3::Rpcs3PerformanceConfig::default()),
            shadps4_perf: Some(shadps4::ShadPs4PerformanceConfig::default()),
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
    launch_with_options(system, rom, paths, config, false, notify)
}

pub fn launch_with_options(
    system: System,
    rom: &Path,
    paths: &Paths,
    config: &EmulatorsConfig,
    resume_state: bool,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    launch_with_config(
        system,
        rom,
        paths,
        config,
        &LaunchOptions { resume_state, embedded: false, ..Default::default() },
        notify,
    )
}

pub fn launch_with_config(
    system: System,
    rom: &Path,
    paths: &Paths,
    config: &EmulatorsConfig,
    options: &LaunchOptions,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    match system.backend() {
        Backend::Libretro { core } => {
            let active_core = options.core_override.as_deref().unwrap_or(core);
            let core_path = paths.cores_dir.join(core_filename(active_core));
            if !core_path.exists() {
                return Err(LaunchError::MissingCore(core_path));
            }
            let runner = RunnerLaunch {
                core_path: &core_path,
                rom,
                save_dir: paths.saves_dir.join(active_core),
                fullscreen: !options.embedded,
                resume_state: options.resume_state,
                embedded: options.embedded,
                auto_save_on_exit: options.auto_save_on_exit,
                volume_pct: options.volume_pct,
                muted: options.muted,
                core_options: options.core_options.clone(),
            };
            launch_runner(system, &runner, paths, notify)
        }
        Backend::Standalone(emulator) => launch_standalone(system, emulator, rom, paths, config, options, notify),
    }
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
        .name(titanyx_ipc::socket_name(&socket_id).map_err(LaunchError::Ipc)?)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()
        .map_err(LaunchError::Ipc)?;

    let shm = if runner.embedded {
        let shm_path = std::env::temp_dir().join(format!("titanyx-fb-{socket_id}.shm"));
        Some(
            ShmHost::create(shm_path, runner.volume_pct, runner.muted, runner.auto_save_on_exit)
                .map_err(LaunchError::Ipc)?,
        )
    } else {
        None
    };

    let spec = LaunchSpec {
        core_path: runner.core_path.to_path_buf(),
        rom_path: runner.rom.to_path_buf(),
        system_dir: paths.system_dir.clone(),
        save_dir: runner.save_dir.clone(),
        socket_name: socket_id,
        fullscreen: runner.fullscreen,
        resume_state: runner.resume_state,
        shm_path: shm.as_ref().map(|s| s.path().to_path_buf()),
        auto_save_on_exit: runner.auto_save_on_exit,
        volume_pct: runner.volume_pct,
        muted: runner.muted,
        core_options: runner.core_options.clone(),
    };
    // `runner_exe` es titanyx.exe: `--runner` lo pone en modo partida.
    let child = spawn(Command::new(&paths.runner_exe).arg("--runner").arg(spec.to_arg()))?;
    let pid = child.id();
    let child = Arc::new(Mutex::new(child));
    let exited = Arc::new(AtomicBool::new(false));
    spawn_ipc_server(listener, control.clone(), exited.clone(), tx.clone(), notify.clone());
    spawn_watcher(child.clone(), Some(exited), tx, notify);
    Ok(GameSession { system, pid, shm, child, control, events, mounted_iso: None })
}

fn launch_standalone(
    system: System,
    emulator: Emulator,
    rom: &Path,
    paths: &Paths,
    config: &EmulatorsConfig,
    options: &LaunchOptions,
    notify: Notify,
) -> Result<GameSession, LaunchError> {
    let launch = config.get(emulator);
    let program = resolve_program(system, &launch.program, paths);
    let mut resume_state_file: Option<std::path::PathBuf> = None;
    let mut mounted_iso: Option<std::path::PathBuf> = None;
    let mut effective_rom = rom.to_path_buf();

    match emulator {
        Emulator::Pcsx2 => {
            resume_state_file = prepare_pcsx2(config, &program, &paths.system_dir, rom, options)?;
        }
        Emulator::Dolphin => prepare_dolphin(&program),
        Emulator::Rpcs3 => {
            let (target, mounted) = prepare_rpcs3(&program, rom, options)?;
            effective_rom = target;
            mounted_iso = mounted;
        }
        Emulator::ShadPs4 => prepare_shadps4(&program, paths, options),
    }
    let mut args = launch.args_for(&effective_rom);
    if options.embedded {
        args = adapt_args_for_embedded(emulator, args, options.language_spanish, resume_state_file.as_deref());
    }
    let mut command = Command::new(&program);
    command.args(args);
    if let Some(dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        // Algunos emuladores buscan sus recursos junto al ejecutable.
        command.current_dir(dir);
    }
    tracing::info!(?emulator, embedded = options.embedded, program = %program.display(), "lanzando motor");
    let (tx, events) = crossbeam_channel::unbounded();
    let child = match spawn(&mut command) {
        Ok(c) => c,
        Err(err) => {
            if let Some(iso) = mounted_iso {
                rpcs3::dismount_ps3_iso(&iso);
            }
            return Err(err);
        }
    };
    let pid = child.id();
    let child = Arc::new(Mutex::new(child));
    spawn_watcher(child.clone(), None, tx, notify);
    Ok(GameSession { system, pid, shm: None, child, control: Arc::new(OnceLock::new()), events, mounted_iso })
}

fn adapt_args_for_embedded(
    emulator: Emulator,
    args: Vec<String>,
    language_spanish: bool,
    resume_state_file: Option<&Path>,
) -> Vec<String> {
    match emulator {
        Emulator::Pcsx2 => {
            let mut out: Vec<String> = args
                .into_iter()
                .filter(|a| !a.eq_ignore_ascii_case("-fullscreen"))
                .collect();
            if let Some(state) = resume_state_file {
                let state_str = state.to_string_lossy().into_owned();
                if let Some(pos) = out.iter().position(|a| a == "--") {
                    out.insert(pos, state_str);
                    out.insert(pos, "-statefile".to_owned());
                } else {
                    out.insert(0, state_str);
                    out.insert(0, "-statefile".to_owned());
                }
            }
            out
        }
        Emulator::Dolphin => {
            let mut out: Vec<String> = args
                .into_iter()
                .map(|a| {
                    if a.eq_ignore_ascii_case("--config=Dolphin.Display.Fullscreen=True") {
                        "--config=Dolphin.Display.Fullscreen=False".to_owned()
                    } else {
                        a
                    }
                })
                .collect();
            out.insert(0, "--config=Dolphin.Display.RenderToMain=True".to_owned());
            if language_spanish {
                // 3 = Español en GameCube (SelectedLanguage) y Wii (SYSCONF.IPL.LNG).
                out.insert(0, "--config=Dolphin.Core.SelectedLanguage=3".to_owned());
                out.insert(0, "--config=SYSCONF.IPL.LNG=3".to_owned());
            }
            out
        }
        Emulator::Rpcs3 => args.into_iter().filter(|a| !a.eq_ignore_ascii_case("--fullscreen")).collect(),
        Emulator::ShadPs4 => {
            let mut out = Vec::with_capacity(args.len() + 2);
            let mut iter = args.into_iter();
            while let Some(a) = iter.next() {
                if a.eq_ignore_ascii_case("--fullscreen") || a.eq_ignore_ascii_case("-f") {
                    let _ = iter.next();
                    continue;
                }
                out.push(a);
            }
            out.insert(0, "false".to_owned());
            out.insert(0, "--fullscreen".to_owned());
            out
        }
    }
}

fn spawn(command: &mut Command) -> Result<Child, LaunchError> {
    // El hijo no hereda la consola del launcher: si esa salida fuera un canal
    // que nadie lee, se llenaría y el juego se bloquearía al escribir un log.
    // El runner escribe su propio registro en data/logs/runner.log.
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map_err(|source| LaunchError::Spawn {
        program: command.get_program().to_string_lossy().into_owned(),
        source,
    })
}

/// Una ruta explícita en `emulators.toml` manda; si solo hay un nombre
/// (valor por defecto), se usa la copia instalada por Titanyx.
fn resolve_program(system: System, configured: &Path, paths: &Paths) -> std::path::PathBuf {
    let is_bare_name = configured.parent().is_none_or(|p| p.as_os_str().is_empty());
    if is_bare_name && let Some(installed) = paths.install_dirs().installed(system.package()) {
        return installed;
    }
    configured.to_path_buf()
}

/// Sin BIOS no se lanza: PCSX2 abriría su asistente y su propia interfaz en
/// vez del juego. Con BIOS, se deja configurado para arrancar el juego directo.
fn prepare_pcsx2(
    config: &EmulatorsConfig,
    program: &Path,
    system_dir: &Path,
    rom: &Path,
    options: &LaunchOptions,
) -> Result<Option<std::path::PathBuf>, LaunchError> {
    let Some(inis) = pcsx2::inis_dir(&config.pcsx2, program) else {
        tracing::warn!("no se encontró la carpeta inis de PS2");
        return Ok(None);
    };
    let bios_dir = pcsx2::bios_dir(&inis);
    let Some(bios) = pcsx2::find_bios(&inis, &bios_dir)
        .or_else(|| pcsx2::try_import_existing_bios(&bios_dir, system_dir))
    else {
        return Err(LaunchError::MissingBios(bios_dir));
    };
    if let Err(error) = pcsx2::ensure_bios_language(&bios_dir, &bios, options.language_spanish) {
        tracing::warn!(%error, "no se pudo ajustar el idioma del NVM de PS2");
    }
    let mut perf = options.pcsx2_perf.clone().unwrap_or_default();
    perf.embedded_window = options.embedded;
    perf.volume_pct = if options.muted { 0 } else { options.volume_pct };
    perf.save_state_on_shutdown = options.auto_save_on_exit;
    perf.language_spanish = options.language_spanish;
    if let Err(error) = pcsx2::write_optimized_config(&inis, &bios, &perf) {
        tracing::warn!(%error, "no se pudo preparar la configuración de PS2");
    }

    let resume_file = if options.resume_state {
        pcsx2::find_resume_state(&inis, rom)
    } else {
        None
    };

    if !config.pcsx2.manage_controllers {
        return Ok(resume_file);
    }
    // Fallos aquí no impiden jugar: se conserva la configuración anterior.
    let pads = controllers::detect();
    if pads.is_empty() {
        tracing::info!("sin mandos conectados: no se tocan los mandos de PS2");
        return Ok(resume_file);
    }
    match pcsx2::write_controller_config(&inis, &pads) {
        Ok(()) => tracing::info!(pads = pads.len(), "mandos configurados para PS2"),
        Err(error) => tracing::warn!(%error, "no se pudo actualizar los mandos de PS2"),
    }
    Ok(resume_file)
}

/// Asegura modo portable en Dolphin para aislar ajustes y evitar diálogos de primera ejecución.
fn prepare_dolphin(program: &Path) {
    if let Some(dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        let portable = dir.join("portable.txt");
        if !portable.exists() {
            let _ = std::fs::write(portable, b"");
        }
    }
}

/// Prepara RPCS3: comprueba firmware instalado, aplica configuración óptima y mandos,
/// monta una `.iso` si procede y aplica ajustes específicos del título.
fn prepare_rpcs3(
    program: &Path,
    rom: &Path,
    options: &LaunchOptions,
) -> Result<(std::path::PathBuf, Option<std::path::PathBuf>), LaunchError> {
    let Some(dir) = rpcs3::rpcs3_dir_from_exe(program) else {
        return Ok((rom.to_path_buf(), None));
    };
    if !rpcs3::is_firmware_installed(&dir) {
        return Err(LaunchError::MissingPs3Firmware);
    }
    let mut perf = options.rpcs3_perf.clone().unwrap_or_default();
    perf.embedded_window = options.embedded;
    perf.volume_pct = if options.muted { 0 } else { options.volume_pct };
    perf.language_spanish = options.language_spanish;
    if let Err(error) = rpcs3::write_optimized_config(&dir, &perf) {
        tracing::warn!(%error, "no se pudo preparar la configuración de PS3");
    }
    let pads = controllers::detect();
    if !pads.is_empty()
        && let Err(error) = rpcs3::write_controller_config(&dir, &pads)
    {
        tracing::warn!(%error, "no se pudieron configurar los mandos de PS3");
    }

    let is_iso = rom
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("iso"));
    if is_iso {
        let mounted = rpcs3::mount_ps3_iso(rom).map_err(LaunchError::InvalidPs3Iso)?;
        if let Some(serial) = mounted.title_id.as_deref().or(options.game_serial.as_deref()) {
            let _ = rpcs3::ensure_game_custom_config(&dir, serial);
        }
        return Ok((mounted.eboot_path, Some(mounted.iso_path)));
    }

    if let Some(serial) = options.game_serial.as_deref() {
        let _ = rpcs3::ensure_game_custom_config(&dir, serial);
    }
    Ok((rom.to_path_buf(), None))
}

fn prepare_shadps4(program: &Path, paths: &Paths, options: &LaunchOptions) {
    let Some(dir) = shadps4::shadps4_dir_from_exe(program) else {
        return;
    };
    let ps4_games = paths
        .system_dir
        .parent()
        .map(|d| d.join("games").join("ps4"))
        .unwrap_or_else(|| dir.join("games"));
    let mut perf = options.shadps4_perf.clone().unwrap_or_default();
    perf.embedded_window = options.embedded;
    perf.volume_pct = if options.muted { 0 } else { options.volume_pct };
    perf.language_spanish = options.language_spanish;
    if let Err(error) = shadps4::write_optimized_config(&dir, &ps4_games, &perf) {
        tracing::warn!(%error, "no se pudo preparar la configuración de PS4");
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
