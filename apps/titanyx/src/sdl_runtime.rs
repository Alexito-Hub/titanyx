//! `SDL3.dll` viaja **dentro** de `titanyx.exe`.
//!
//! El ejecutable enlaza SDL3 con carga diferida (`/DELAYLOAD:SDL3.dll`, ver
//! `build.rs`): Windows no busca la DLL al arrancar, sino en la primera
//! llamada a SDL. Antes de esa llamada, `prepare` la extrae (una sola vez por
//! versión) a `%LOCALAPPDATA%\Auralix\Titanyx\data\runtime\sdl3-<huella>\` y
//! añade esa carpeta a la búsqueda de DLL. Si hay una `SDL3.dll` junto al
//! ejecutable (compilaciones de desarrollo), se usa esa.
//!
//! Debe llamarse al principio de `main`, en la interfaz y en el modo runner.

#[cfg(windows)]
const EMBEDDED_SDL3: &[u8] = include_bytes!("../../../vendor/SDL3/lib/x64/SDL3.dll");

#[cfg(windows)]
pub fn prepare() {
    use std::os::windows::ffi::OsStrExt;

    unsafe extern "system" {
        fn SetDllDirectoryW(path: *const u16) -> i32;
    }

    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        && exe_dir.join("SDL3.dll").is_file()
    {
        return;
    }
    let Some(dirs) = directories::ProjectDirs::from("dev", "Auralix", "Titanyx") else {
        return;
    };
    // La huella del contenido separa versiones: actualizar Titanyx nunca
    // reutiliza una DLL antigua ni pisa la que usa otra copia abierta.
    let fingerprint = EMBEDDED_SDL3.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let dir = dirs
        .data_local_dir()
        .join("runtime")
        .join(format!("sdl3-{fingerprint:016x}"));
    let dll = dir.join("SDL3.dll");
    let up_to_date = std::fs::metadata(&dll).is_ok_and(|m| m.len() == EMBEDDED_SDL3.len() as u64);
    if !up_to_date {
        let temp = dir.join(format!("SDL3.dll.{}.tmp", std::process::id()));
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&temp, EMBEDDED_SDL3))
            .and_then(|()| std::fs::rename(&temp, &dll));
        if let Err(error) = written {
            let _ = std::fs::remove_file(&temp);
            // Otra instancia pudo escribirla a la vez: si ya está completa, vale.
            if !std::fs::metadata(&dll).is_ok_and(|m| m.len() == EMBEDDED_SDL3.len() as u64) {
                eprintln!("Titanyx: no se pudo preparar SDL3.dll: {error}");
                return;
            }
        }
    }
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: cadena UTF-16 terminada en nulo que vive durante la llamada.
    unsafe { SetDllDirectoryW(wide.as_ptr()) };
}

#[cfg(not(windows))]
pub fn prepare() {}
