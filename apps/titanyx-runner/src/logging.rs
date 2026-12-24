//! Registro del runner en `data/logs/runner.log` (la sesión anterior queda en
//! `runner.prev.log`). En release el runner no tiene consola: sin este fichero
//! un cuelgue o un error no dejaría ningún rastro.
//!
//! Nivel: `RUST_LOG` si existe; si no, `info`.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

/// Carpeta de registros (la misma raíz de datos que usa el launcher).
pub fn logs_dir() -> Option<PathBuf> {
    let data = match std::env::var_os(titanyx_ipc::DATA_DIR_VAR) {
        Some(dir) => PathBuf::from(dir),
        None => directories::ProjectDirs::from("dev", "Auralix", "Titanyx")?
            .data_dir()
            .to_path_buf(),
    };
    Some(data.join("logs"))
}

/// Devuelve la ruta del fichero de registro si se pudo crear.
pub fn init() -> Option<PathBuf> {
    let filter = || EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let path = logs_dir().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        let path = dir.join("runner.log");
        if path.exists() {
            let _ = std::fs::rename(&path, dir.join("runner.prev.log"));
        }
        Some(path)
    });
    let file = path.as_ref().and_then(|p| File::create(p).ok());

    let file_layer = file.map(|file| fmt::layer().with_ansi(false).with_writer(Mutex::new(file)));
    // En depuración, además, a la consola.
    let console_layer = cfg!(debug_assertions).then(fmt::layer);
    tracing_subscriber::registry()
        .with(filter())
        .with(file_layer)
        .with(console_layer)
        .init();

    // Un pánico (en Rust o devuelto por el núcleo a través de un callback)
    // queda registrado junto con lo último que dijo el núcleo.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("pánico: {info}");
        for line in titanyx_libretro::recent_core_logs()
            .iter()
            .rev()
            .take(10)
            .rev()
        {
            tracing::error!(target: "nucleo", "{line}");
        }
        default_hook(info);
    }));
    path
}
