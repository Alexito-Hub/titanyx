//! Módulos del sistema de PS4 (`.sprx`) que algunos juegos necesitan.
//!
//! El núcleo los busca en `shadPS4/sys_modules` dentro de `emulators/`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const RECOMMENDED_SYS_MODULES: &[&str] = &[
    "libSceNgs2.sprx",
    "libSceFiber.sprx",
    "libSceUlt.sprx",
    "libSceJson.sprx",
    "libSceJson2.sprx",
    "libSceFont.sprx",
    "libSceFontFt.sprx",
    "libSceFreeTypeOt.sprx",
    "libSceLibcInternal.sprx",
];

#[derive(Debug, Clone, Default)]
pub struct SysModulesStatus {
    pub present: Vec<String>,
    pub missing: Vec<String>,
    pub total_sprx: usize,
}

pub fn sys_modules_dir(shadps4_dir: &Path) -> PathBuf {
    shadps4_dir.join("sys_modules")
}

/// Comprueba cuántos módulos `.sprx` de PS4 hay instalados en `sys_modules/`.
pub fn check_sys_modules(shadps4_dir: &Path) -> SysModulesStatus {
    let dir = sys_modules_dir(shadps4_dir);
    let mut found_lower = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                && let Some(name) = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
            {
                found_lower.push(name);
            }
        }
    }
    let mut present = Vec::new();
    let mut missing = Vec::new();
    for &rec in RECOMMENDED_SYS_MODULES {
        if found_lower.iter().any(|f| f == &rec.to_ascii_lowercase()) {
            present.push(rec.to_owned());
        } else {
            missing.push(rec.to_owned());
        }
    }
    SysModulesStatus {
        present,
        missing,
        total_sprx: found_lower.len(),
    }
}

/// Instala módulos `.sprx` aportados por el usuario (archivos `.sprx`, carpetas o `.zip`) en `sys_modules/`.
pub fn install_sys_modules(shadps4_dir: &Path, sources: &[PathBuf]) -> Result<usize, String> {
    let dst_dir = sys_modules_dir(shadps4_dir);
    fs::create_dir_all(&dst_dir).map_err(|e| format!("no se pudo crear sys_modules: {e}"))?;
    let mut count = 0usize;

    for src in sources {
        if src.is_dir() {
            for entry in walkdir::WalkDir::new(src)
                .follow_links(false)
                .into_iter()
                .flatten()
            {
                let p = entry.path();
                if entry.file_type().is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                    && let Some(name) = p.file_name()
                {
                    fs::copy(p, dst_dir.join(name)).map_err(|e| e.to_string())?;
                    count += 1;
                }
            }
        } else if src.is_file() {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "sprx" {
                if let Some(name) = src.file_name() {
                    fs::copy(src, dst_dir.join(name)).map_err(|e| e.to_string())?;
                    count += 1;
                }
            } else if ext == "zip" {
                let file = fs::File::open(src).map_err(|e| e.to_string())?;
                let mut zip =
                    zip::ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;
                for i in 0..zip.len() {
                    let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
                    if entry.is_dir() {
                        continue;
                    }
                    let Some(enclosed) = entry.enclosed_name() else {
                        continue;
                    };
                    if enclosed
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                        && let Some(fname) = enclosed.file_name()
                    {
                        let mut out =
                            fs::File::create(dst_dir.join(fname)).map_err(|e| e.to_string())?;
                        io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
                        count += 1;
                    }
                }
            }
        }
    }

    if count == 0 {
        return Err(
            "no se encontró ningún módulo .sprx de PS4 en los archivos seleccionados".into(),
        );
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_and_reports_system_modules() {
        let dir = std::env::temp_dir().join(format!("titanyx-ps4-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("libSceFont.sprx");
        fs::write(&src, b"ELF").unwrap();
        assert_eq!(install_sys_modules(&dir, &[src]).unwrap(), 1);
        let status = check_sys_modules(&dir);
        assert_eq!(status.present, vec!["libSceFont.sprx"]);
        assert!(status.missing.iter().any(|m| m == "libSceNgs2.sprx"));
        let _ = fs::remove_dir_all(&dir);
    }
}
