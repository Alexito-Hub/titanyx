//! Configuración y soporte de módulos LLE (`sys_modules/*.sprx`) para **shadPS4** (v0.21.0+).
//!
//! La versión moderna de shadPS4 usa `user/config.json` y carga juegos ya extraídos
//! (carpetas `CUSAxxxxx` con `eboot.bin` y `sce_sys/param.sfo`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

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

#[derive(Debug, Clone)]
pub struct ShadPs4PerformanceConfig {
    pub neo_mode: bool,
    pub vsync: bool,
    pub volume_pct: u8,
    pub language_spanish: bool,
    pub embedded_window: bool,
}

impl Default for ShadPs4PerformanceConfig {
    fn default() -> Self {
        Self {
            neo_mode: false,
            vsync: true,
            volume_pct: 100,
            language_spanish: true,
            embedded_window: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SysModulesStatus {
    pub present: Vec<String>,
    pub missing: Vec<String>,
    pub total_sprx: usize,
}

pub fn shadps4_dir_from_exe(program: &Path) -> Option<PathBuf> {
    program.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf)
}

pub fn sys_modules_dir(shadps4_dir: &Path) -> PathBuf {
    shadps4_dir.join("user").join("sys_modules")
}

/// Comprueba cuántos módulos `.sprx` de PS4 hay instalados en `user/sys_modules/`.
pub fn check_sys_modules(shadps4_dir: &Path) -> SysModulesStatus {
    let dir = sys_modules_dir(shadps4_dir);
    let mut found_lower = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                && let Some(name) = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase())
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
    SysModulesStatus { present, missing, total_sprx: found_lower.len() }
}

/// Instala módulos `.sprx` aportados por el usuario (archivos `.sprx`, carpetas o `.zip`) en `user/sys_modules/`.
pub fn install_sys_modules(shadps4_dir: &Path, sources: &[PathBuf]) -> Result<usize, String> {
    let dst_dir = sys_modules_dir(shadps4_dir);
    fs::create_dir_all(&dst_dir).map_err(|e| format!("no se pudo crear sys_modules: {e}"))?;
    let mut count = 0usize;

    for src in sources {
        if src.is_dir() {
            for entry in walkdir::WalkDir::new(src).follow_links(false).into_iter().flatten() {
                let p = entry.path();
                if entry.file_type().is_file()
                    && p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                    && let Some(name) = p.file_name()
                {
                    fs::copy(p, dst_dir.join(name)).map_err(|e| e.to_string())?;
                    count += 1;
                }
            }
        } else if src.is_file() {
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext == "sprx" {
                if let Some(name) = src.file_name() {
                    fs::copy(src, dst_dir.join(name)).map_err(|e| e.to_string())?;
                    count += 1;
                }
            } else if ext == "zip" {
                let file = fs::File::open(src).map_err(|e| e.to_string())?;
                let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;
                for i in 0..zip.len() {
                    let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
                    if entry.is_dir() {
                        continue;
                    }
                    let Some(enclosed) = entry.enclosed_name() else { continue };
                    if enclosed
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
                        && let Some(fname) = enclosed.file_name()
                    {
                        let mut out = fs::File::create(dst_dir.join(fname)).map_err(|e| e.to_string())?;
                        io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
                        count += 1;
                    }
                }
            }
        }
    }

    if count == 0 {
        return Err("no se encontró ningún módulo .sprx de PS4 en los archivos seleccionados".into());
    }
    Ok(count)
}

/// Escribe la configuración óptima en `user/config.json` usando exactamente el esquema v0.21.0 de shadPS4.
pub fn write_optimized_config(
    shadps4_dir: &Path,
    ps4_games_dir: &Path,
    perf: &ShadPs4PerformanceConfig,
) -> io::Result<()> {
    let user_dir = shadps4_dir.join("user");
    fs::create_dir_all(&user_dir)?;
    let cfg_path = user_dir.join("config.json");

    let mut root: Value = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(|v: &Value| v.is_object())
        .unwrap_or_else(|| Value::Object(Map::new()));

    let sys_mods = sys_modules_dir(shadps4_dir);
    let _ = fs::create_dir_all(&sys_mods);

    // 1. General
    let general = ensure_object(&mut root, "General");
    // console_language: 4 = Español, 1 = Inglés (sceSystemServiceParamId).
    general.insert("console_language".into(), json!(if perf.language_spanish { 4 } else { 1 }));
    general.insert("volume_slider".into(), json!(perf.volume_pct.min(100)));
    general.insert("neo_mode".into(), json!(perf.neo_mode));
    general.insert("show_splash".into(), json!(false));
    general.insert("show_fps_counter".into(), json!(false));
    general.insert("sys_modules_dir".into(), json!(sys_mods.to_string_lossy().into_owned()));

    let games_str = ps4_games_dir.to_string_lossy().into_owned();
    let dirs_arr = general
        .entry("install_dirs")
        .or_insert_with(|| Value::Array(Vec::new()));
    if !dirs_arr.is_array() {
        *dirs_arr = Value::Array(Vec::new());
    }
    if let Some(arr) = dirs_arr.as_array_mut() {
        let already = arr.iter().any(|item| {
            item.get("path")
                .and_then(Value::as_str)
                .is_some_and(|p| p.eq_ignore_ascii_case(&games_str))
        });
        if !already {
            arr.push(json!({ "path": games_str, "enabled": true }));
        }
    }

    // 2. GPU
    let gpu = ensure_object(&mut root, "GPU");
    gpu.insert("full_screen".into(), json!(!perf.embedded_window));
    gpu.insert(
        "full_screen_mode".into(),
        json!(if perf.embedded_window { "Windowed" } else { "Fullscreen (Borderless)" }),
    );
    gpu.insert("present_mode".into(), json!(if perf.vsync { "Fifo" } else { "Mailbox" }));
    gpu.insert("null_gpu".into(), json!(false));

    // 3. Vulkan
    let vulkan = ensure_object(&mut root, "Vulkan");
    vulkan.insert("gpu_id".into(), json!(-1));
    vulkan.insert("vkvalidation_enabled".into(), json!(false));
    vulkan.insert("pipeline_cache_enabled".into(), json!(true));
    vulkan.insert("pipeline_cache_archived".into(), json!(true));

    let text = serde_json::to_string_pretty(&root).map_err(io::Error::other)?;
    let tmp = cfg_path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    if cfg_path.exists() {
        let _ = fs::remove_file(&cfg_path);
    }
    fs::rename(tmp, cfg_path)
}

fn ensure_object<'a>(root: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    let obj = root.as_object_mut().expect("root siempre es objeto");
    let entry = obj.entry(key).or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("entry es objeto")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_shadps4_config_json_preserving_extra_keys() {
        let dir = std::env::temp_dir().join(format!("titanyx-shadps4-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("user")).unwrap();
        fs::write(
            dir.join("user").join("config.json"),
            r#"{"General":{"custom_user_key":123},"Trophy":{"trophy_key":"abc"}}"#,
        )
        .unwrap();

        let games = dir.join("games").join("ps4");
        let perf = ShadPs4PerformanceConfig {
            neo_mode: true,
            vsync: false,
            volume_pct: 85,
            language_spanish: true,
            embedded_window: true,
        };
        write_optimized_config(&dir, &games, &perf).unwrap();
        let parsed: Value = serde_json::from_str(&fs::read_to_string(dir.join("user").join("config.json")).unwrap()).unwrap();
        assert_eq!(parsed["General"]["custom_user_key"], 123);
        assert_eq!(parsed["Trophy"]["trophy_key"], "abc");
        assert_eq!(parsed["General"]["console_language"], 4);
        assert_eq!(parsed["General"]["neo_mode"], true);
        assert_eq!(parsed["GPU"]["full_screen"], false);
        assert_eq!(parsed["GPU"]["present_mode"], "Mailbox");
        assert_eq!(parsed["Vulkan"]["pipeline_cache_enabled"], true);

        let src_sprx = dir.join("libSceFont.sprx");
        fs::write(&src_sprx, b"ELF").unwrap();
        assert_eq!(install_sys_modules(&dir, &[src_sprx]).unwrap(), 1);
        let status = check_sys_modules(&dir);
        assert_eq!(status.present, vec!["libSceFont.sprx"]);
        assert!(status.missing.iter().any(|m| m == "libSceNgs2.sprx"));

        let _ = fs::remove_dir_all(&dir);
    }
}
