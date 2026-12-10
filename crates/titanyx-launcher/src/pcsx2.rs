//! Configuración automática de mandos en `PCSX2.ini` (PCSX2 Qt 2.x).
//!
//! Solo se tocan las claves de botones/ejes de `[Pad1]`/`[Pad2]` y
//! `[InputSources] SDL`; el resto del fichero (y los demás ajustes de esas
//! secciones, como zonas muertas) se conserva tal cual. Antes de la primera
//! modificación se guarda una copia `PCSX2.ini.titanyx-bak`.
//!
//! Los nombres de los bindings (`SDL-0/A`, `SDL-0/+LeftTrigger`…) son los del
//! mapeo automático de PCSX2. Si una versión futura los cambia, basta con
//! editar [`BINDINGS`].

use std::path::{Path, PathBuf};

use crate::config::Pcsx2Config;
use crate::controllers::DetectedPad;

/// PCSX2 tiene dos puertos sin multitap.
pub const MAX_PADS: usize = 2;

/// (clave de PCSX2 2.x, control SDL) para un DualShock 2.
/// Nota: PCSX2 Qt 2.x usa `FaceSouth/FaceEast/FaceWest/FaceNorth` (no `A/B/X/Y`).
const BINDINGS: &[(&str, &str)] = &[
    ("Up", "DPadUp"),
    ("Right", "DPadRight"),
    ("Down", "DPadDown"),
    ("Left", "DPadLeft"),
    ("Triangle", "FaceNorth"),
    ("Circle", "FaceEast"),
    ("Cross", "FaceSouth"),
    ("Square", "FaceWest"),
    ("Select", "Back"),
    ("Start", "Start"),
    ("L1", "LeftShoulder"),
    ("L2", "+LeftTrigger"),
    ("R1", "RightShoulder"),
    ("R2", "+RightTrigger"),
    ("L3", "LeftStick"),
    ("R3", "RightStick"),
    ("LUp", "-LeftY"),
    ("LRight", "+LeftX"),
    ("LDown", "+LeftY"),
    ("LLeft", "-LeftX"),
    ("RUp", "-RightY"),
    ("RRight", "+RightX"),
    ("RDown", "+RightY"),
    ("RLeft", "-RightX"),
    ("LargeMotor", "LargeMotor"),
    ("SmallMotor", "SmallMotor"),
];

/// Atajos de PCSX2 que desactivamos para que NINGÚN botón del mando (como Círculo/FaceEast)
/// ni teclado (como Escape/Espacio) mueva la pantalla o abra menús externos de PCSX2.
const CLEARED_HOTKEYS: &[&str] = &[
    "ToggleFullscreen",
    "OpenPauseMenu",
    "TogglePause",
    "CycleAspectRatio",
    "CycleInterlaceMode",
    "ToggleSoftwareRendering",
    "ToggleFrameLimit",
    "ToggleSlowMotion",
    "ToggleTurbo",
    "HoldTurbo",
    "Screenshot",
    "GSDumpSingleFrame",
    "GSDumpMultiFrame",
];

/// Carpeta `inis`: la configurada, la portable (junto al exe) o la de usuario.
pub fn inis_dir(config: &Pcsx2Config, program: &Path) -> Option<PathBuf> {
    if let Some(dir) = &config.inis_dir {
        return Some(dir.clone());
    }
    if let Some(exe_dir) = program.parent().filter(|d| !d.as_os_str().is_empty()) {
        let portable = ["portable.ini", "portable.txt"].iter().any(|f| exe_dir.join(f).exists());
        if portable {
            return Some(exe_dir.join("inis"));
        }
    }
    let user_dir = if cfg!(windows) || cfg!(target_os = "macos") {
        directories::UserDirs::new()?.document_dir()?.join("PCSX2")
    } else {
        directories::BaseDirs::new()?.config_dir().join("PCSX2")
    };
    Some(user_dir.join("inis"))
}

/// Tamaño de una BIOS de PS2 volcada (ROM0). Algunas revisiones ocupan el doble.
const BIOS_MIN: u64 = 4 * 1024 * 1024;
const BIOS_MAX: u64 = 8 * 1024 * 1024;
/// Ficheros que acompañan a un volcado de BIOS pero no lo son.
const BIOS_COMPANIONS: &[&str] = &["nvm", "mec", "rom1", "rom2", "erom", "diff", "ini", "txt"];

/// Carpeta de BIOS que usa PCSX2: `[Folders] Bios` del INI, relativa a la carpeta
/// de datos (la que contiene `inis`), o `bios` si no está configurada.
pub fn bios_dir(inis_dir: &Path) -> PathBuf {
    let data_root = inis_dir.parent().unwrap_or(inis_dir);
    let configured = std::fs::read_to_string(inis_dir.join("PCSX2.ini"))
        .ok()
        .and_then(|text| IniDoc::parse(&text).get("Folders", "Bios"))
        .filter(|value| !value.is_empty());
    match configured {
        Some(value) => data_root.join(value),
        None => data_root.join("bios"),
    }
}

/// ¿Parece un volcado de BIOS de PS2? Solo se mira el tamaño y la extensión:
/// la validación real la hace PCSX2 al arrancar.
pub fn is_bios_candidate(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if BIOS_COMPANIONS.contains(&ext.as_str()) {
        return false;
    }
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && (BIOS_MIN..=BIOS_MAX).contains(&m.len()))
}

/// Nombre del fichero de BIOS que debe usar PCSX2: el ya configurado si sigue
/// existiendo; si no, el primer volcado válido de la carpeta.
pub fn find_bios(inis_dir: &Path, bios_dir: &Path) -> Option<String> {
    let configured = std::fs::read_to_string(inis_dir.join("PCSX2.ini"))
        .ok()
        .and_then(|text| IniDoc::parse(&text).get("Filenames", "BIOS"))
        .filter(|name| !name.is_empty() && is_bios_candidate(&bios_dir.join(name)));
    if configured.is_some() {
        return configured;
    }
    let mut names: Vec<String> = std::fs::read_dir(bios_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| is_bios_candidate(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Copia o extrae la BIOS que aporta el usuario a la carpeta de PCSX2 (una sola vez:
/// después el original puede borrarse). Acepta `.bin`/`.rom`/`.rom0` y paquetes `.zip`/`.7z`.
/// Devuelve el nombre del fichero principal de BIOS instalado.
pub fn install_bios(source: &Path, bios_dir: &Path) -> std::io::Result<String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "zip" || ext == "7z" {
        return install_bios_archive(source, &ext, bios_dir);
    }
    if !is_bios_candidate(source) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "ese archivo no parece una BIOS de PS2 (debe ocupar 4 MB o ser un .zip/.7z con la BIOS)",
        ));
    }
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "nombre de archivo inválido"))?;
    std::fs::create_dir_all(bios_dir)?;
    copy_file_atomic(source, &bios_dir.join(&name))?;
    Ok(name)
}

fn install_bios_archive(archive: &Path, ext: &str, bios_dir: &Path) -> std::io::Result<String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage = std::env::temp_dir().join(format!("titanyx-ps2bios-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&stage)?;

    let outcome = (|| -> std::io::Result<String> {
        if ext == "zip" {
            let file = std::fs::File::open(archive)?;
            let mut zip = zip::ZipArchive::new(file)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("ZIP inválido: {e}")))?;
            zip.extract(&stage)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("error extrayendo ZIP: {e}")))?;
        } else {
            sevenz_rust2::decompress_file(archive, &stage)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("error extrayendo 7z: {e}")))?;
        }

        let mut bios_files: Vec<PathBuf> = Vec::new();
        let mut companions: Vec<PathBuf> = Vec::new();
        for entry in walkdir::WalkDir::new(&stage).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if is_bios_candidate(p) {
                bios_files.push(p.to_path_buf());
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "nvm" | "mec" | "rom1" | "rom2" | "erom"))
            {
                companions.push(p.to_path_buf());
            }
        }

        if bios_files.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "el paquete no contiene ninguna BIOS válida de PS2 (archivo de 4 MB)",
            ));
        }

        std::fs::create_dir_all(bios_dir)?;
        let mut installed_names = Vec::new();
        for src in bios_files {
            if let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) {
                copy_file_atomic(&src, &bios_dir.join(&name))?;
                installed_names.push(name);
            }
        }
        for comp in companions {
            if let Some(name) = comp.file_name() {
                let _ = copy_file_atomic(&comp, &bios_dir.join(name));
            }
        }

        installed_names.sort_by_key(|n| {
            let l = n.to_ascii_lowercase();
            let prio = if l.contains("70012") || l.contains("usa") {
                0u8
            } else if l.contains("39004") || l.contains("eur") {
                1
            } else {
                2
            };
            (prio, l)
        });
        installed_names
            .into_iter()
            .next()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "sin BIOS instalada"))
    })();

    let _ = std::fs::remove_dir_all(&stage);
    outcome
}

/// Busca si ya existe una BIOS de PS2 en instalaciones previas del PC (PCSX2, RetroArch o `data/system`)
/// y la copia automáticamente a `bios_dir` para no molestar al usuario si ya la tenía.
pub fn try_import_existing_bios(bios_dir: &Path, system_dir: &Path) -> Option<String> {
    let mut dirs = vec![system_dir.to_path_buf()];
    if let Some(user) = directories::UserDirs::new()
        && let Some(docs) = user.document_dir()
    {
        dirs.push(docs.join("PCSX2").join("bios"));
    }
    if let Some(base) = directories::BaseDirs::new() {
        let cfg = base.config_dir();
        dirs.push(cfg.join("PCSX2").join("bios"));
        dirs.push(cfg.join("RetroArch").join("system"));
        dirs.push(cfg.join("RetroArch").join("system").join("pcsx2").join("bios"));
    }
    for dir in dirs {
        if dir == bios_dir || !dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_bios_candidate(&p) && let Ok(name) = install_bios(&p, bios_dir) {
                tracing::info!(bios = %name, from = %dir.display(), "BIOS de PS2 detectada e importada automáticamente");
                return Some(name);
            }
        }
    }
    None
}

fn copy_file_atomic(source: &Path, target: &Path) -> std::io::Result<()> {
    let temp = target.with_extension("titanyx-tmp");
    std::fs::copy(source, &temp)?;
    if target.exists() {
        let _ = std::fs::remove_file(target);
    }
    std::fs::rename(&temp, target)
}

/// Perfil de rendimiento/vídeo aplicado por Titanyx a `PCSX2.ini` antes de iniciar PS2.
#[derive(Debug, Clone)]
pub struct Pcsx2PerformanceConfig {
    /// `-1` Auto, `14` Vulkan, `12` Direct3D 12, `13` Direct3D 11, `10` OpenGL.
    pub renderer: i32,
    /// `1` Nativa, `2` HD 720p, `3` Full HD 1080p, `4` 1440p.
    pub upscale_multiplier: u8,
    /// `"Auto 4:3/3:2"`, `"16:9"` o `"Stretch"`.
    pub aspect_ratio: String,
    pub widescreen_patches: bool,
    pub anisotropic_filtering: u8,
    pub vsync: bool,
    pub mtvu: bool,
    pub embedded_window: bool,
    pub volume_pct: u8,
    pub save_state_on_shutdown: bool,
    pub language_spanish: bool,
}

impl Default for Pcsx2PerformanceConfig {
    fn default() -> Self {
        Self {
            renderer: -1,
            upscale_multiplier: 2,
            aspect_ratio: "16:9".to_owned(),
            widescreen_patches: true,
            anisotropic_filtering: 4,
            vsync: true,
            mtvu: true,
            embedded_window: true,
            volume_pct: 100,
            save_state_on_shutdown: true,
            language_spanish: true,
        }
    }
}

/// Busca el estado de reanudación automático (`<SERIAL> (<CRC>).resume.p2s`) en `sstates/`.
pub fn find_resume_state(inis_dir: &Path, rom_path: &Path) -> Option<PathBuf> {
    let serial = crate::detect::ps2_disc_serial(rom_path)?;
    let prefix = format!("{serial} (").to_ascii_lowercase();
    let sstates_dir = inis_dir.parent().unwrap_or(inis_dir).join("sstates");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in std::fs::read_dir(&sstates_dir).ok()?.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with(&prefix) && name.ends_with(".resume.p2s") {
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(t, _)| mtime > *t) {
                best = Some((mtime, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Configura el idioma de la BIOS PS2 en su fichero `.nvm` (1024 bytes) a Español (`0x03`)
/// o Inglés (`0x01`) con el checksum exacto de Sony, evitando que la BIOS arranque en inglés.
pub fn ensure_bios_language(bios_dir: &Path, bios_file: &str, spanish: bool) -> std::io::Result<()> {
    let bios_path = bios_dir.join(bios_file);
    let nvm_path = bios_path.with_extension("nvm");
    let mut nvm = match std::fs::read(&nvm_path) {
        Ok(data) if data.len() == 1024 => data,
        _ => vec![0u8; 1024],
    };
    let lang_code: u8 = if spanish { 0x03 } else { 0x01 };
    if patch_nvm_language(&mut nvm, lang_code) {
        let temp = nvm_path.with_extension("nvm.titanyx-tmp");
        std::fs::write(&temp, &nvm)?;
        if nvm_path.exists() {
            let _ = std::fs::remove_file(&nvm_path);
        }
        std::fs::rename(&temp, &nvm_path)?;
    }
    Ok(())
}

/// Parchea en memoria el bloque `OSDConfig` (idioma + checksum) de un NVM PS2 de 1024 bytes.
pub fn patch_nvm_language(nvm: &mut [u8], lang_code: u8) -> bool {
    if nvm.len() != 1024 {
        return false;
    }
    let before = nvm.to_vec();

    // Asegurar `regparams` (0x180, 12 bytes) no nulo para BIOS >= v2.00 (evita que el motor reinicie el NVM a inglés).
    if nvm[0x180..0x18C].iter().all(|&b| b == 0) {
        // AAspaAM (América/Español)
        nvm[0x180..0x18C].copy_from_slice(&[0x41, 0x41, 0x73, 0x70, 0x61, 0x41, 0x4D, 0, 0, 0, 0, 0]);
    }
    // Asegurar `ilinkId` no nulo en ambos layouts (v0..v1.60 en 0x1C0 y v1.70+ en 0x1E0).
    const ILINK_DEFAULT: [u8; 8] = [0x00, 0xAC, 0xFF, 0xFF, 0xFF, 0xFF, 0xB9, 0x86];
    if nvm[0x1E0..0x1E8].iter().all(|&b| b == 0) {
        nvm[0x1E0..0x1E8].copy_from_slice(&ILINK_DEFAULT);
        nvm[0x1E8..0x1EA].copy_from_slice(&[0x00, 0x18]);
    }
    if nvm[0x1C0..0x1C8].iter().all(|&b| b == 0) {
        nvm[0x1C0..0x1C8].copy_from_slice(&ILINK_DEFAULT);
    }

    // Parchear `config1 + 0x10` en ambos layouts de BIOS PS2:
    // - 0x2C0 para BIOS v1.70+ (p. ej. SCPH-70012 / 77001 / 90001)
    // - 0x310 para BIOS v1.00..v1.60 (p. ej. SCPH-39001)
    for offset in [0x2C0usize, 0x310usize] {
        let block = &mut nvm[offset..offset + 16];
        if block.iter().all(|&b| b == 0) {
            block.copy_from_slice(&[0x30, 0x20 | (lang_code & 0x1F), 0x81, 0x0E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        } else {
            block[1] = (block[1] & !0x1F) | (lang_code & 0x1F);
        }
        let sum = block[..15].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        block[15] = sum;
    }

    nvm != before.as_slice()
}

/// Deja PCSX2 listo para abrir el juego directamente: sin asistente inicial,
/// sin ventana principal, sin confirmación al salir y con la BIOS elegida.
/// Si `PCSX2.ini` aún no existe se crea solo con estas claves: PCSX2 completa
/// el resto con sus valores por defecto.
pub fn write_frontend_config(inis_dir: &Path, bios_file: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(inis_dir)?;
    // Asegura la carpeta de Memory Cards junto a `inis` para que los juegos de PS2 puedan guardar siempre.
    if let Some(root) = inis_dir.parent() {
        let _ = std::fs::create_dir_all(root.join("memcards"));
    }
    update_ini(inis_dir, true, |ini| apply_frontend(ini, bios_file))
}

/// Escribe `PCSX2.ini` con el perfil optimizado de Titanyx (gráficos, MTVU, relación de aspecto,
/// volumen y modo ventana acoplada dentro de Titanyx).
pub fn write_optimized_config(
    inis_dir: &Path,
    bios_file: &str,
    perf: &Pcsx2PerformanceConfig,
) -> std::io::Result<()> {
    std::fs::create_dir_all(inis_dir)?;
    if let Some(root) = inis_dir.parent() {
        let _ = std::fs::create_dir_all(root.join("memcards"));
    }
    update_ini(inis_dir, true, |ini| apply_optimized(ini, bios_file, perf))
}

pub fn apply_optimized(ini: &str, bios_file: &str, perf: &Pcsx2PerformanceConfig) -> String {
    let mut doc = IniDoc::parse(ini);
    doc.set("UI", "SetupWizardIncomplete", "false");
    doc.set("UI", "StartFullscreen", if perf.embedded_window { "false" } else { "true" });
    doc.set("UI", "HideMainWindowWhenRunning", "true");
    doc.set("UI", "RenderToSeparateWindow", if perf.embedded_window { "true" } else { "false" });
    doc.set("UI", "DoubleClickTogglesFullscreen", "false");
    doc.set("UI", "ConfirmShutdown", "false");
    doc.set("UI", "DisableWindowResize", "false");
    doc.set("UI", "InhibitScreensaver", "true");
    doc.set("UI", "PreferEnglishGameList", "false");
    doc.set("UI", "Language", if perf.language_spanish { "es-419" } else { "en-US" });
    doc.set("AutoUpdater", "CheckAtStartup", "false");

    doc.set("EmuCore", "EnableFastBoot", "true");
    doc.set("EmuCore", "EnableGameFixes", "true");
    doc.set("EmuCore", "EnableNoInterlacingPatches", "true");
    doc.set(
        "EmuCore",
        "EnableWideScreenPatches",
        if perf.widescreen_patches { "true" } else { "false" },
    );
    doc.set(
        "EmuCore",
        "SaveStateOnShutdown",
        if perf.save_state_on_shutdown { "true" } else { "false" },
    );

    doc.set("EmuCore/Speedhacks", "vuThread", if perf.mtvu { "true" } else { "false" });
    doc.set("EmuCore/Speedhacks", "vu1Instant", "true");

    doc.set("EmuCore/GS", "Renderer", &perf.renderer.to_string());
    doc.set("EmuCore/GS", "upscale_multiplier", &perf.upscale_multiplier.clamp(1, 6).to_string());
    doc.set("EmuCore/GS", "AspectRatio", &perf.aspect_ratio);
    doc.set("EmuCore/GS", "MaxAnisotropy", &perf.anisotropic_filtering.to_string());
    doc.set("EmuCore/GS", "VsyncEnable", if perf.vsync { "1" } else { "0" });
    doc.set("EmuCore/GS", "TexturePreloading", "2");
    for osd_key in [
        "OsdShowMessages",
        "OsdShowIndicators",
        "OsdShowSettings",
        "OsdShowFPS",
        "OsdShowSpeed",
        "OsdShowResolution",
        "OsdShowCPU",
        "OsdShowGPU",
        "OsdShowVideoCapture",
        "OsdShowInputRec",
        "OsdShowInputs",
        "OsdshowPatches",
        "OsdShowVersion",
        "OsdShowHardwareInfo",
    ] {
        doc.set("EmuCore/GS", osd_key, "false");
    }

    doc.set("SPU2/Output", "FinalVolume", &perf.volume_pct.min(100).to_string());

    // Desactivar atajos internos del motor para que Círculo (FaceEast), Escape o Espacio
    // nunca muevan la ventana ni abran overlays externos.
    for key in CLEARED_HOTKEYS {
        doc.set("Hotkeys", key, "");
    }

    // Reparar bindings antiguos `SDL-N/A|B|X|Y` por los nombres de PCSX2 2.x (`FaceSouth/East/West/North`).
    for pad_sec in ["Pad1", "Pad2"] {
        for (btn, old_suffix, new_suffix) in [
            ("Cross", "/A", "/FaceSouth"),
            ("Circle", "/B", "/FaceEast"),
            ("Square", "/X", "/FaceWest"),
            ("Triangle", "/Y", "/FaceNorth"),
        ] {
            if let Some(val) = doc.get(pad_sec, btn)
                && val.starts_with("SDL-")
                && val.ends_with(old_suffix)
            {
                let fixed = format!("{}{new_suffix}", &val[..val.len() - old_suffix.len()]);
                doc.set(pad_sec, btn, &fixed);
            }
        }
        if doc.get(pad_sec, "Analog").is_some_and(|v| v.ends_with("/Guide")) {
            doc.set(pad_sec, "Analog", "");
        }
    }

    doc.set_if_missing("MemoryCards", "Slot1_Enable", "true");
    doc.set_if_missing("MemoryCards", "Slot1_Filename", "Mcd001.ps2");
    doc.set_if_missing("MemoryCards", "Slot2_Enable", "true");
    doc.set_if_missing("MemoryCards", "Slot2_Filename", "Mcd002.ps2");
    doc.set("Filenames", "BIOS", bios_file);
    doc.render()
}

/// Deja PCSX2 listo para abrir el juego directamente: sin asistente inicial,
/// sin ventana principal, sin auto-actualizador, con arranque rápido, Memory Cards
/// activas y la BIOS elegida.
pub fn apply_frontend(ini: &str, bios_file: &str) -> String {
    let mut doc = IniDoc::parse(ini);
    doc.set("UI", "SetupWizardIncomplete", "false");
    doc.set("UI", "StartFullscreen", "true");
    doc.set("UI", "HideMainWindowWhenRunning", "true");
    doc.set("UI", "RenderToSeparateWindow", "false");
    doc.set("UI", "ConfirmShutdown", "false");
    doc.set("AutoUpdater", "CheckAtStartup", "false");
    doc.set("EmuCore", "EnableFastBoot", "true");
    doc.set_if_missing("MemoryCards", "Slot1_Enable", "true");
    doc.set_if_missing("MemoryCards", "Slot1_Filename", "Mcd001.ps2");
    doc.set_if_missing("MemoryCards", "Slot2_Enable", "true");
    doc.set_if_missing("MemoryCards", "Slot2_Filename", "Mcd002.ps2");
    doc.set("Filenames", "BIOS", bios_file);
    doc.render()
}

/// Requiere que `PCSX2.ini` exista (lo crea [`write_frontend_config`]).
pub fn write_controller_config(inis_dir: &Path, pads: &[DetectedPad]) -> std::io::Result<()> {
    update_ini(inis_dir, false, |ini| apply_controllers(ini, pads))
}

/// Reescribe `PCSX2.ini` con una copia de seguridad previa y escritura atómica.
fn update_ini(inis_dir: &Path, create: bool, transform: impl FnOnce(&str) -> String) -> std::io::Result<()> {
    let ini_path = inis_dir.join("PCSX2.ini");
    let original = match std::fs::read_to_string(&ini_path) {
        Ok(text) => text,
        Err(error) if create && error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };

    let backup = inis_dir.join("PCSX2.ini.titanyx-bak");
    if !original.is_empty() && !backup.exists() {
        std::fs::write(&backup, &original)?;
    }

    let updated = transform(&original);
    if updated != original {
        // Escritura atómica: PCSX2 nunca ve un fichero a medias.
        let temp = inis_dir.join("PCSX2.ini.titanyx-tmp");
        std::fs::write(&temp, &updated)?;
        std::fs::rename(&temp, &ini_path)?;
    }
    Ok(())
}

/// Transformación pura del texto del INI (testeable sin disco).
pub fn apply_controllers(ini: &str, pads: &[DetectedPad]) -> String {
    let mut doc = IniDoc::parse(ini);
    doc.set("InputSources", "SDL", "true");
    for (port, pad) in pads.iter().take(MAX_PADS).enumerate() {
        let section = format!("Pad{}", port + 1);
        doc.set(&section, "Type", "DualShock2");
        for (key, control) in BINDINGS {
            doc.set(&section, key, &format!("SDL-{}/{}", pad.sdl_index, control));
        }
    }
    doc.render()
}

/// Editor INI mínimo que conserva orden, comentarios y finales de línea.
struct IniDoc {
    /// (nombre de sección, líneas). La primera entrada (`""`) es el preámbulo.
    sections: Vec<(String, Vec<String>)>,
    newline: &'static str,
}

impl IniDoc {
    fn parse(text: &str) -> Self {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut sections = vec![(String::new(), Vec::new())];
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(name) = trimmed.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                sections.push((name.trim().to_owned(), Vec::new()));
            } else if let Some((_, lines)) = sections.last_mut() {
                lines.push(line.to_owned());
            }
        }
        Self { sections, newline }
    }

    fn set(&mut self, section: &str, key: &str, value: &str) {
        let new_line = format!("{key} = {value}");
        let index = match self.sections.iter().position(|(name, _)| name.eq_ignore_ascii_case(section)) {
            Some(index) => index,
            None => {
                self.sections.push((section.to_owned(), Vec::new()));
                self.sections.len() - 1
            }
        };
        let lines = &mut self.sections[index].1;
        let existing = lines.iter_mut().find(|line| {
            line.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        });
        match existing {
            Some(line) => *line = new_line,
            None => {
                // Insertar antes de las líneas en blanco finales de la sección.
                let at = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
                lines.insert(at, new_line);
            }
        }
    }

    fn set_if_missing(&mut self, section: &str, key: &str, value: &str) {
        if self.get(section, key).is_none_or(|v| v.is_empty()) {
            self.set(section, key, value);
        }
    }

    fn get(&self, section: &str, key: &str) -> Option<String> {
        let (_, lines) = self.sections.iter().find(|(name, _)| name.eq_ignore_ascii_case(section))?;
        lines.iter().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_owned())
        })
    }

    fn render(&self) -> String {
        let mut out = String::new();
        for (name, lines) in &self.sections {
            if !name.is_empty() {
                if !out.is_empty() && !out.ends_with(&format!("{0}{0}", self.newline)) {
                    out.push_str(self.newline);
                }
                out.push_str(&format!("[{name}]{}", self.newline));
            }
            for line in lines {
                out.push_str(line);
                out.push_str(self.newline);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(index: u32) -> DetectedPad {
        DetectedPad { sdl_index: index, name: "Xbox Controller".into() }
    }

    const SAMPLE: &str = "[UI]\r\nTheme = darkfusion\r\n\r\n[InputSources]\r\nKeyboard = true\r\nSDL = false\r\n\r\n[Pad1]\r\nType = DualShock2\r\nDeadzone = 0.1\r\nCross = Keyboard/X\r\n\r\n";

    #[test]
    fn rewrites_bindings_and_keeps_the_rest() {
        let out = apply_controllers(SAMPLE, &[pad(0)]);
        assert!(out.contains("Theme = darkfusion\r\n"));
        assert!(out.contains("Keyboard = true\r\n"));
        assert!(out.contains("SDL = true\r\n"));
        assert!(!out.contains("SDL = false"));
        assert!(out.contains("Deadzone = 0.1\r\n"), "ajustes no gestionados se conservan");
        assert!(out.contains("Cross = SDL-0/FaceSouth\r\n"));
        assert!(out.contains("Circle = SDL-0/FaceEast\r\n"));
        assert!(out.contains("Triangle = SDL-0/FaceNorth\r\n"));
        assert!(out.contains("Square = SDL-0/FaceWest\r\n"));
        assert!(!out.contains("Keyboard/X"));
        assert!(out.contains("L2 = SDL-0/+LeftTrigger\r\n"));
        assert!(!out.contains("[Pad2]"));
    }

    #[test]
    fn creates_second_port_and_caps_at_two() {
        let out = apply_controllers(SAMPLE, &[pad(0), pad(1), pad(2)]);
        assert!(out.contains("[Pad2]"));
        assert!(out.contains("Cross = SDL-1/FaceSouth"));
        assert!(!out.contains("[Pad3]"));
        assert!(!out.contains("SDL-2/"));
    }

    #[test]
    fn frontend_skips_wizard_and_sets_bios() {
        let ini = "[UI]
SetupWizardIncomplete = true
StartFullscreen = false

[Filenames]
BIOS = 
";
        let out = apply_frontend(ini, "SCPH-70012.bin");
        assert!(out.contains("SetupWizardIncomplete = false
"));
        assert!(out.contains("StartFullscreen = true
"));
        assert!(out.contains("HideMainWindowWhenRunning = true
"));
        assert!(out.contains("BIOS = SCPH-70012.bin
"));
        assert_eq!(apply_frontend(&out, "SCPH-70012.bin"), out, "idempotente");
        assert!(apply_frontend("", "x.bin").starts_with("[UI]"), "crea un INI mínimo");
    }

    #[test]
    fn bios_is_copied_found_and_configured() {
        let tmp = std::env::temp_dir().join(format!("titanyx-pcsx2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let inis = tmp.join("pcsx2").join("inis");
        let bios_dir = bios_dir(&inis);
        assert_eq!(bios_dir, tmp.join("pcsx2").join("bios"));
        assert_eq!(find_bios(&inis, &bios_dir), None, "sin BIOS no se lanza");

        let downloads = tmp.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let small = downloads.join("nota.bin");
        std::fs::write(&small, b"no").unwrap();
        assert!(install_bios(&small, &bios_dir).is_err(), "un archivo pequeño no es una BIOS");

        let dump = downloads.join("SCPH-70012.bin");
        std::fs::write(&dump, vec![0u8; BIOS_MIN as usize]).unwrap();
        assert_eq!(install_bios(&dump, &bios_dir).unwrap(), "SCPH-70012.bin");
        std::fs::remove_file(&dump).unwrap();
        assert_eq!(find_bios(&inis, &bios_dir).as_deref(), Some("SCPH-70012.bin"), "la copia sobrevive al original");

        write_frontend_config(&inis, "SCPH-70012.bin").unwrap();
        let ini = std::fs::read_to_string(inis.join("PCSX2.ini")).unwrap();
        assert!(ini.contains("SetupWizardIncomplete = false"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn idempotent() {
        let once = apply_controllers(SAMPLE, &[pad(0)]);
        assert_eq!(apply_controllers(&once, &[pad(0)]), once);
    }

    #[test]
    fn optimized_config_sets_embedded_hd_and_performance_flags() {
        let perf = Pcsx2PerformanceConfig {
            renderer: 14,
            upscale_multiplier: 2,
            aspect_ratio: "16:9".to_owned(),
            widescreen_patches: true,
            anisotropic_filtering: 4,
            vsync: true,
            mtvu: true,
            embedded_window: true,
            volume_pct: 85,
            save_state_on_shutdown: true,
            language_spanish: true,
        };
        let out = apply_optimized("[Hotkeys]\nToggleFullscreen = SDL-0/FaceEast\n", "SCPH-70012.bin", &perf);
        assert!(out.contains("StartFullscreen = false"));
        assert!(out.contains("RenderToSeparateWindow = true"));
        assert!(out.contains("HideMainWindowWhenRunning = true"));
        assert!(out.contains("DoubleClickTogglesFullscreen = false"));
        assert!(out.contains("SaveStateOnShutdown = true"));
        assert!(out.contains("Language = es-419"));
        assert!(out.contains("ToggleFullscreen = \n"));
        assert!(out.contains("OpenPauseMenu = \n"));
        assert!(out.contains("Renderer = 14"));
        assert!(out.contains("upscale_multiplier = 2"));
        assert!(out.contains("AspectRatio = 16:9"));
        assert!(out.contains("vuThread = true"));
        assert!(out.contains("FinalVolume = 85"));
        assert!(out.contains("BIOS = SCPH-70012.bin"));
    }

    #[test]
    fn patches_ps2_nvm_language_to_spanish_with_valid_checksum() {
        let mut nvm = vec![0u8; 1024];
        nvm[0x2C0..0x2D0].copy_from_slice(&[0x30, 0x21, 0x81, 0x0E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE0]);
        assert!(patch_nvm_language(&mut nvm, 0x03));
        assert_eq!(nvm[0x2C1], 0x23);
        assert_eq!(nvm[0x2CF], 0xE2);
        assert_eq!(nvm[0x311], 0x23);
        assert_eq!(nvm[0x31F], 0xE2);
        assert!(!patch_nvm_language(&mut nvm, 0x03), "idempotente");
    }
}
