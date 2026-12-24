use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::fs::File;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use libloading::Library;
use memmap2::Mmap;

use crate::callbacks::{self, EnvState, Frontend, PixelFormat, Session};
use crate::ffi::{self, retro_game_info, retro_system_av_info, retro_system_info};

/// libretro no admite dos núcleos en el mismo proceso.
static CORE_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("ya hay un núcleo cargado en este proceso")]
    AlreadyLoaded,
    #[error("no se pudo cargar la librería: {0}")]
    Library(#[from] libloading::Error),
    #[error("versión de API libretro incompatible: {0}")]
    ApiVersion(u32),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("ruta con bytes nulos")]
    InvalidPath,
    #[error("el núcleo rechazó el juego")]
    GameRejected,
    #[error("no hay juego cargado")]
    NoGame,
    #[error("el núcleo falló al serializar/deserializar el estado")]
    State,
}

#[derive(Debug, Clone)]
pub struct CoreDirs {
    pub system: PathBuf,
    pub saves: PathBuf,
}

#[derive(Debug, Clone)]
pub struct CoreInfo {
    pub name: String,
    pub version: String,
    pub extensions: Vec<String>,
    pub need_fullpath: bool,
}

type Fn0 = unsafe extern "C" fn();

/// Punteros copiados de la librería: válidos mientras viva `Core::_lib`.
struct Api {
    init: Fn0,
    deinit: Fn0,
    run: Fn0,
    reset: Fn0,
    unload_game: Fn0,
    get_system_av_info: unsafe extern "C" fn(*mut retro_system_av_info),
    load_game: unsafe extern "C" fn(*const retro_game_info) -> bool,
    serialize_size: unsafe extern "C" fn() -> usize,
    serialize: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    unserialize: unsafe extern "C" fn(*const c_void, usize) -> bool,
    set_controller_port_device: unsafe extern "C" fn(c_uint, c_uint),
    get_memory_data: Option<unsafe extern "C" fn(c_uint) -> *mut c_void>,
    get_memory_size: Option<unsafe extern "C" fn(c_uint) -> usize>,
}

/// Datos que deben sobrevivir mientras el juego esté cargado.
struct LoadedGame {
    _path: Option<CString>,
    _rom: Option<Mmap>,
}

pub struct Core {
    api: Api,
    info: CoreInfo,
    av_info: retro_system_av_info,
    game: Option<LoadedGame>,
    _not_send: PhantomData<*const ()>,
    // Último campo: se libera después de que `Drop` llame a retro_deinit.
    _lib: Library,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {
        // SAFETY: la firma coincide con la declarada en libretro.h.
        *unsafe { $lib.get(concat!($name, "\0").as_bytes()) }?
    };
}

impl Core {
    pub fn load(
        path: &Path,
        frontend: Box<dyn Frontend>,
        dirs: &CoreDirs,
    ) -> Result<Self, CoreError> {
        Self::load_with_options(path, frontend, dirs, &[])
    }

    pub fn load_with_options(
        path: &Path,
        frontend: Box<dyn Frontend>,
        dirs: &CoreDirs,
        core_options: &[(String, String)],
    ) -> Result<Self, CoreError> {
        if CORE_ACTIVE.swap(true, Ordering::AcqRel) {
            return Err(CoreError::AlreadyLoaded);
        }
        Self::load_inner(path, frontend, dirs, core_options).inspect_err(|_| {
            callbacks::uninstall();
            CORE_ACTIVE.store(false, Ordering::Release);
        })
    }

    fn load_inner(
        path: &Path,
        frontend: Box<dyn Frontend>,
        dirs: &CoreDirs,
        core_options: &[(String, String)],
    ) -> Result<Self, CoreError> {
        // SAFETY: cargar una librería ejecuta sus constructores; los núcleos
        // vienen del buildbot oficial de libretro o del usuario.
        let lib = unsafe { Library::new(path) }?;

        let api_version: unsafe extern "C" fn() -> u32 = sym!(lib, "retro_api_version");
        let version = unsafe { api_version() };
        if version != ffi::RETRO_API_VERSION {
            return Err(CoreError::ApiVersion(version));
        }

        let mut variables = HashMap::with_capacity(core_options.len());
        for (k, v) in core_options {
            if let (Ok(ck), Ok(cv)) = (CString::new(k.as_str()), CString::new(v.as_str())) {
                variables.insert(ck, cv);
            }
        }

        callbacks::install(Session {
            frontend,
            env: EnvState {
                pixel_format: PixelFormat::Xrgb1555,
                system_dir: path_to_cstring(&dirs.system)?,
                save_dir: path_to_cstring(&dirs.saves)?,
                variables,
                variables_dirty: false,
                hw: None,
            },
            audio: Vec::with_capacity(8192),
        });

        let set_env: unsafe extern "C" fn(ffi::retro_environment_t) =
            sym!(lib, "retro_set_environment");
        let set_video: unsafe extern "C" fn(ffi::retro_video_refresh_t) =
            sym!(lib, "retro_set_video_refresh");
        let set_sample: unsafe extern "C" fn(ffi::retro_audio_sample_t) =
            sym!(lib, "retro_set_audio_sample");
        let set_batch: unsafe extern "C" fn(ffi::retro_audio_sample_batch_t) =
            sym!(lib, "retro_set_audio_sample_batch");
        let set_poll: unsafe extern "C" fn(ffi::retro_input_poll_t) =
            sym!(lib, "retro_set_input_poll");
        let set_state: unsafe extern "C" fn(ffi::retro_input_state_t) =
            sym!(lib, "retro_set_input_state");
        let get_system_info: unsafe extern "C" fn(*mut retro_system_info) =
            sym!(lib, "retro_get_system_info");

        let api = Api {
            init: sym!(lib, "retro_init"),
            deinit: sym!(lib, "retro_deinit"),
            run: sym!(lib, "retro_run"),
            reset: sym!(lib, "retro_reset"),
            unload_game: sym!(lib, "retro_unload_game"),
            get_system_av_info: sym!(lib, "retro_get_system_av_info"),
            load_game: sym!(lib, "retro_load_game"),
            serialize_size: sym!(lib, "retro_serialize_size"),
            serialize: sym!(lib, "retro_serialize"),
            unserialize: sym!(lib, "retro_unserialize"),
            set_controller_port_device: sym!(lib, "retro_set_controller_port_device"),
            get_memory_data: unsafe { lib.get(b"retro_get_memory_data\0").ok().map(|s| *s) },
            get_memory_size: unsafe { lib.get(b"retro_get_memory_size\0").ok().map(|s| *s) },
        };

        // SAFETY: orden exigido por libretro: environment antes de init.
        let info = unsafe {
            set_env(callbacks::environment);
            set_video(callbacks::video_refresh);
            set_sample(callbacks::audio_sample);
            set_batch(callbacks::audio_sample_batch);
            set_poll(callbacks::input_poll);
            set_state(callbacks::input_state);
            (api.init)();

            let mut raw = std::mem::zeroed::<retro_system_info>();
            get_system_info(&mut raw);
            CoreInfo {
                name: cstr_lossy(raw.library_name),
                version: cstr_lossy(raw.library_version),
                extensions: cstr_lossy(raw.valid_extensions)
                    .split('|')
                    .filter(|e| !e.is_empty())
                    .map(str::to_ascii_lowercase)
                    .collect(),
                need_fullpath: raw.need_fullpath,
            }
        };
        tracing::info!(core = %info.name, version = %info.version, "núcleo cargado");

        Ok(Self {
            api,
            info,
            av_info: retro_system_av_info::default(),
            game: None,
            _not_send: PhantomData,
            _lib: lib,
        })
    }

    pub fn info(&self) -> &CoreInfo {
        &self.info
    }

    pub fn av_info(&self) -> &retro_system_av_info {
        &self.av_info
    }

    /// Si el núcleo acepta datos en memoria, la ROM se mapea (mmap): el SO
    /// carga páginas bajo demanda y puede descartarlas, en vez de copiar
    /// cientos de MB al heap.
    pub fn load_game(&mut self, rom: &Path) -> Result<(), CoreError> {
        let path = path_to_cstring(rom)?;
        let mmap = if self.info.need_fullpath {
            None
        } else {
            // SAFETY: el fichero no debe truncarse mientras el juego esté abierto.
            Some(unsafe { Mmap::map(&File::open(rom)?) }?)
        };

        let game_info = retro_game_info {
            path: path.as_ptr(),
            data: mmap
                .as_ref()
                .map_or(std::ptr::null(), |m| m.as_ptr().cast()),
            size: mmap.as_ref().map_or(0, |m| m.len()),
            meta: std::ptr::null(),
        };

        // SAFETY: `game_info` y sus buffers viven en `self.game` tras la carga.
        if !unsafe { (self.api.load_game)(&game_info) } {
            return Err(CoreError::GameRejected);
        }
        self.game_loaded(LoadedGame {
            _path: Some(path),
            _rom: mmap,
        });
        Ok(())
    }

    /// Arranca la consola sin juego (solo algunos núcleos: PS2 abre su menú).
    pub fn start_without_game(&mut self) -> Result<(), CoreError> {
        // SAFETY: libretro admite un puntero nulo si el núcleo declara `SUPPORT_NO_GAME`.
        if !unsafe { (self.api.load_game)(std::ptr::null()) } {
            return Err(CoreError::GameRejected);
        }
        self.game_loaded(LoadedGame {
            _path: None,
            _rom: None,
        });
        Ok(())
    }

    fn game_loaded(&mut self, game: LoadedGame) {
        // SAFETY: el núcleo acaba de aceptar el juego.
        unsafe { (self.api.get_system_av_info)(&mut self.av_info) };
        self.game = Some(game);
        let geometry = self.av_info.geometry;
        let hw = callbacks::with_session(None, |s| {
            s.env.hw.inspect(|_| s.frontend.hw_prepare(&geometry))
        });
        // Fuera de la sesión: el núcleo llama a otros callbacks desde aquí.
        if let Some(reset) = hw.and_then(|hw| hw.reset) {
            // SAFETY: el contexto está activo en este hilo desde `hw_render`.
            unsafe { reset() };
        }
    }

    /// Emula un frame. Vídeo, audio e input llegan al `Frontend`.
    pub fn run_frame(&mut self) {
        // SAFETY: el núcleo está inicializado y en el hilo que lo cargó.
        unsafe { (self.api.run)() };
        callbacks::flush_audio();
    }

    /// Conecta un tipo de mando a un puerto. Debe llamarse con el juego cargado.
    pub fn set_port_device(&mut self, port: u32, device: u32) {
        // SAFETY: función obligatoria de la API; el núcleo ignora los valores que no conoce.
        unsafe { (self.api.set_controller_port_device)(port, device) };
    }

    pub fn reset(&mut self) {
        unsafe { (self.api.reset)() };
    }

    pub fn save_state(&mut self) -> Result<Vec<u8>, CoreError> {
        self.game.as_ref().ok_or(CoreError::NoGame)?;
        let size = unsafe { (self.api.serialize_size)() };
        let mut buffer = vec![0u8; size];
        if unsafe { (self.api.serialize)(buffer.as_mut_ptr().cast(), size) } {
            Ok(buffer)
        } else {
            Err(CoreError::State)
        }
    }

    pub fn load_state(&mut self, state: &[u8]) -> Result<(), CoreError> {
        self.game.as_ref().ok_or(CoreError::NoGame)?;
        if unsafe { (self.api.unserialize)(state.as_ptr().cast(), state.len()) } {
            Ok(())
        } else {
            Err(CoreError::State)
        }
    }

    /// Lee la región de memoria del núcleo (`RETRO_MEMORY_SAVE_RAM`, `RETRO_MEMORY_RTC`).
    pub fn memory(&self, id: c_uint) -> Option<&[u8]> {
        self.game.as_ref()?;
        let (get_data, get_size) = (self.api.get_memory_data?, self.api.get_memory_size?);
        let size = unsafe { get_size(id) };
        if size == 0 {
            return None;
        }
        let ptr = unsafe { get_data(id) };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: libretro garantiza que el búfer es válido y de tamaño `size` mientras el juego siga cargado.
        Some(unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) })
    }

    /// Restaura una región de memoria persistente (p. ej. Memory Card 1 de PS1 o SRAM de SNES/GBA/NES).
    pub fn load_memory(&mut self, id: c_uint, data: &[u8]) -> bool {
        if self.game.is_none() || data.is_empty() {
            return false;
        }
        let (Some(get_data), Some(get_size)) = (self.api.get_memory_data, self.api.get_memory_size)
        else {
            return false;
        };
        let size = unsafe { get_size(id) };
        let ptr = unsafe { get_data(id) };
        if size == 0 || ptr.is_null() {
            return false;
        }
        let copy_len = size.min(data.len());
        // SAFETY: `ptr` apunta a `size` bytes escribibles proporcionados por el núcleo.
        let dst = unsafe { std::slice::from_raw_parts_mut(ptr.cast::<u8>(), size) };
        dst[..copy_len].copy_from_slice(&data[..copy_len]);
        true
    }

    pub fn save_ram(&self) -> Option<&[u8]> {
        self.memory(ffi::RETRO_MEMORY_SAVE_RAM)
    }

    pub fn load_save_ram(&mut self, data: &[u8]) -> bool {
        self.load_memory(ffi::RETRO_MEMORY_SAVE_RAM, data)
    }

    pub fn rtc_ram(&self) -> Option<&[u8]> {
        self.memory(ffi::RETRO_MEMORY_RTC)
    }

    pub fn load_rtc_ram(&mut self, data: &[u8]) -> bool {
        self.load_memory(ffi::RETRO_MEMORY_RTC, data)
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let hw = callbacks::with_session(None, |s| s.env.hw.take());
        // SAFETY: orden de cierre de libretro: context_destroy → unload_game →
        // deinit. El contexto GPU sigue vivo: lo tiene el frontend, que se
        // suelta en `uninstall`.
        unsafe {
            if self.game.is_some()
                && let Some(destroy) = hw.and_then(|hw| hw.destroy)
            {
                destroy();
            }
            if self.game.take().is_some() {
                (self.api.unload_game)();
            }
            (self.api.deinit)();
        }
        callbacks::uninstall();
        CORE_ACTIVE.store(false, Ordering::Release);
    }
}

fn path_to_cstring(path: &Path) -> Result<CString, CoreError> {
    CString::new(path.to_string_lossy().into_owned()).map_err(|_| CoreError::InvalidPath)
}

/// # Safety
/// `ptr` es nulo o apunta a una cadena C terminada en nulo.
unsafe fn cstr_lossy(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned()
    }
}
