//! Configuración automática, gestión de firmware/PKG/RAP/ISO y perfiles por juego de **RPCS3** (PS3).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::controllers::DetectedPad;

#[derive(Debug, Clone)]
pub struct Rpcs3PerformanceConfig {
    /// 100 = 720p nativa, 150 = 1080p, 200 = 1440p.
    pub resolution_scale_pct: u16,
    pub vsync: bool,
    pub volume_pct: u8,
    pub language_spanish: bool,
    pub embedded_window: bool,
}

impl Default for Rpcs3PerformanceConfig {
    fn default() -> Self {
        Self {
            resolution_scale_pct: 100,
            vsync: false,
            volume_pct: 100,
            language_spanish: true,
            embedded_window: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct MountedPs3Iso {
    pub iso_path: PathBuf,
    pub eboot_path: PathBuf,
    pub title_id: Option<String>,
}

pub fn rpcs3_dir_from_exe(program: &Path) -> Option<PathBuf> {
    program.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf)
}

pub fn is_firmware_installed(rpcs3_dir: &Path) -> bool {
    rpcs3_dir.join("dev_flash").join("vsh").join("module").is_dir()
}

pub fn hdd_games_dir(rpcs3_dir: &Path) -> PathBuf {
    rpcs3_dir.join("dev_hdd0").join("game")
}

pub fn exdata_dir(rpcs3_dir: &Path) -> PathBuf {
    rpcs3_dir.join("dev_hdd0").join("home").join("00000001").join("exdata")
}

/// Instala un archivo oficial `PS3UPDAT.PUP` usando el CLI silencioso de RPCS3.
pub fn install_firmware_file(rpcs3_exe: &Path, pup_path: &Path) -> Result<(), String> {
    let dir = rpcs3_dir_from_exe(rpcs3_exe).ok_or_else(|| "ruta de RPCS3 inválida".to_owned())?;
    ensure_silent_gui(&dir);
    let mut cmd = Command::new(rpcs3_exe);
    cmd.args(["--no-gui", "--installfw"]).arg(pup_path).current_dir(&dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd.status().map_err(|e| format!("no se pudo ejecutar RPCS3: {e}"))?;
    if !status.success() {
        return Err(format!("RPCS3 no pudo instalar el firmware (código {status})"));
    }
    if !is_firmware_installed(&dir) {
        return Err("RPCS3 terminó sin instalar dev_flash: verifica que sea un PS3UPDAT.PUP válido".into());
    }
    Ok(())
}

/// Instala un paquete `.pkg` de PS3 (juego digital, actualización o DLC) en `dev_hdd0`.
pub fn install_pkg(rpcs3_exe: &Path, pkg_path: &Path) -> Result<(), String> {
    let dir = rpcs3_dir_from_exe(rpcs3_exe).ok_or_else(|| "ruta de RPCS3 inválida".to_owned())?;
    ensure_silent_gui(&dir);
    let mut cmd = Command::new(rpcs3_exe);
    cmd.args(["--no-gui", "--installpkg"]).arg(pkg_path).current_dir(&dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd.status().map_err(|e| format!("no se pudo ejecutar RPCS3: {e}"))?;
    if !status.success() {
        return Err(format!("RPCS3 rechazó el paquete .pkg (código {status})"));
    }
    Ok(())
}

/// Copia una licencia `.rap` (16 bytes exactos) a `dev_hdd0/home/00000001/exdata/`.
pub fn install_rap(rpcs3_dir: &Path, rap_path: &Path) -> Result<String, String> {
    let meta = fs::metadata(rap_path).map_err(|e| format!("no se pudo leer .rap: {e}"))?;
    if meta.len() != 16 {
        return Err(format!(
            "archivo .rap inválido: debe medir exactamente 16 bytes (mide {})",
            meta.len()
        ));
    }
    let name = rap_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "nombre .rap inválido".to_owned())?;
    let dir = exdata_dir(rpcs3_dir);
    fs::create_dir_all(&dir).map_err(|e| format!("no se pudo crear exdata: {e}"))?;
    fs::copy(rap_path, dir.join(&name)).map_err(|e| format!("no se pudo copiar .rap: {e}"))?;
    Ok(name)
}

pub fn ensure_silent_gui(rpcs3_dir: &Path) {
    let gui_dir = rpcs3_dir.join("GuiConfigs");
    if fs::create_dir_all(&gui_dir).is_err() {
        return;
    }
    let ini_path = gui_dir.join("CurrentSettings.ini");
    let mut text = fs::read_to_string(&ini_path).unwrap_or_default();
    if !text.contains("showWelcomeScreen=") {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("[main_window]\nshowWelcomeScreen=false\n\n[Meta]\ncheckUpdateStart=false\n");
        let _ = fs::write(&ini_path, text);
    }
}

/// Escribe la configuración global óptima (`config/config.yml`) sin pisar claves personalizadas ajenas.
pub fn write_optimized_config(rpcs3_dir: &Path, perf: &Rpcs3PerformanceConfig) -> io::Result<()> {
    ensure_silent_gui(rpcs3_dir);
    let cfg_dir = rpcs3_dir.join("config");
    fs::create_dir_all(&cfg_dir)?;
    let yml_path = cfg_dir.join("config.yml");
    let existing = fs::read_to_string(&yml_path).unwrap_or_default();

    let scale = perf.resolution_scale_pct.clamp(50, 300).to_string();
    let vol = perf.volume_pct.min(100).to_string();
    let vsync = if perf.vsync { "true" } else { "false" };
    let start_fs = if perf.embedded_window { "false" } else { "true" };
    let lang = if perf.language_spanish { "Spanish" } else { "English (US)" };

    let updated = upsert_yaml_sections(
        &existing,
        &[
            (
                "Core",
                &[
                    ("PPU Decoder", "Recompiler (LLVM)"),
                    ("SPU Decoder", "Recompiler (LLVM)"),
                    ("SPU Block Size", "Safe"),
                    ("SPU Cache", "true"),
                ],
            ),
            (
                "Video",
                &[
                    ("Renderer", "Vulkan"),
                    ("Resolution Scale", &scale),
                    ("Aspect ratio", "16:9"),
                    ("Shader Mode", "Async Recompiler with Shader Interpreter"),
                    ("VSync", vsync),
                    ("Disable On-Disk Shader Cache", "false"),
                ],
            ),
            ("Audio", &[("Master Volume", &vol)]),
            ("System", &[("Language", lang)]),
            (
                "Miscellaneous",
                &[
                    ("Automatically start games after boot", "true"),
                    ("Exit RPCS3 when process finishes", "true"),
                    ("Start games in fullscreen mode", start_fs),
                    ("Show mouse and keyboard toggle hint", "false"),
                ],
            ),
        ],
    );
    fs::write(yml_path, updated)
}

/// Configura los mandos SDL en `config/input_configs/global/Default.yml` si no hay config previa del usuario.
pub fn write_controller_config(rpcs3_dir: &Path, pads: &[DetectedPad]) -> io::Result<()> {
    if pads.is_empty() {
        return Ok(());
    }
    let dir = rpcs3_dir.join("config").join("input_configs").join("global");
    fs::create_dir_all(&dir)?;
    let path = dir.join("Default.yml");
    if path.is_file() {
        // Solo asegurar SDL si el usuario todavía estaba en Null.
        let text = fs::read_to_string(&path).unwrap_or_default();
        if !text.contains("Handler: \"Null\"") && !text.contains("Handler: Null") {
            return Ok(());
        }
    }
    let mut yml = String::new();
    for idx in 1..=pads.len().min(2) {
        let sdl_idx = idx - 1;
        yml.push_str(&format!(
            "Player {idx} Input:\n  Handler: SDL\n  Device: DualSense Wireless Controller {sdl_idx}\n"
        ));
    }
    if !path.is_file() {
        fs::write(path, yml)?;
    } else {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let patched = text
            .replace("Handler: \"Null\"", "Handler: SDL")
            .replace("Handler: Null", "Handler: SDL");
        fs::write(path, patched)?;
    }
    Ok(())
}

/// Aplica recomendaciones conocidas por `TITLE_ID` en `config/custom_configs/config_<SERIAL>.yml`
/// si aún no existe configuración específica para ese juego.
pub fn ensure_game_custom_config(rpcs3_dir: &Path, serial: &str) -> io::Result<()> {
    let clean = serial.trim().to_ascii_uppercase().replace('-', "");
    if clean.is_empty() {
        return Ok(());
    }
    let Some(overrides) = known_game_overrides(&clean) else {
        return Ok(());
    };
    let dir = rpcs3_dir.join("config").join("custom_configs");
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!("config_{clean}.yml"));
    if file.is_file() {
        return Ok(());
    }
    let content = upsert_yaml_sections("", overrides);
    fs::write(file, content)
}

fn known_game_overrides(serial: &str) -> Option<&'static [(&'static str, &'static [(&'static str, &'static str)])]> {
    match serial {
        // Demon's Souls, The Last of Us, God of War III / Ascension, Uncharted 1-3, MGS4, RDR, GT5/6, Infamous, Killzone:
        // requieren `Write Color Buffers: true` para no verse negros o con artefactos.
        "BLUS30443" | "BLES00932" | "BCJS30022" | "BCJS70013" // Demon's Souls
        | "BCUS98174" | "BCES01584" | "BCES01585" | "BCAS20270" | "BCJS37010" // The Last of Us
        | "BCUS98111" | "BCES00510" | "BCES00799" | "BCAS20102" | "BCJS37001" // God of War III
        | "BCUS98232" | "BCES01741" | "BCES01742" | "BCAS20282" // God of War: Ascension
        | "BCUS98103" | "BCES00065" // Uncharted 1
        | "BCUS98123" | "BCES00509" | "BCES00727" // Uncharted 2
        | "BCUS98233" | "BCES01175" | "BCES01176" // Uncharted 3
        | "BLUS30109" | "BLES00246" | "BLJM67001" // Metal Gear Solid 4
        | "BLUS30418" | "BLES00680" | "BLUS30711" | "BLES01179" // Red Dead Redemption
        | "BCUS98114" | "BCES00569" | "BCUS98296" | "BCES01893" // Gran Turismo 5 & 6
        | "BCUS98116" | "BCES00081" | "BCUS98167" | "BCES01007" // Killzone 2 & 3
        | "BCUS98119" | "BCES00220" | "BCUS98125" | "BCES01143" // inFAMOUS 1 & 2
        => Some(&[
            ("Core", &[("SPU Block Size", "Safe")]),
            ("Video", &[("Write Color Buffers", "true")]),
        ]),
        // Persona 5: estable con SPU Safe y Async Shader Interpreter.
        "BLUS31604" | "NPEB02436" | "NPUB31848" | "BLJM61346" | "NPJB00790" => Some(&[
            ("Core", &[("SPU Block Size", "Safe"), ("SPU Decoder", "Recompiler (LLVM)")]),
        ]),
        _ => None,
    }
}

/// Monta una `.iso` de PS3 en Windows (solo lectura, nativo) y valida que esté descifrada
/// comprobando la cabecera `SCE\0` / `\x7FELF` de `PS3_GAME\USRDIR\EBOOT.BIN`.
#[cfg(windows)]
pub fn mount_ps3_iso(iso_path: &Path) -> Result<MountedPs3Iso, String> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;

    let escaped = iso_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$img = Mount-DiskImage -ImagePath '{escaped}' -PassThru -ErrorAction Stop; \
         ($img | Get-Volume).DriveLetter"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("no se pudo montar la ISO de PS3: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "no se pudo montar la imagen ISO de PS3".into()
        } else {
            err
        });
    }
    let letter_str = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let Some(letter) = letter_str.chars().find(|c| c.is_ascii_alphabetic()) else {
        dismount_ps3_iso(iso_path);
        return Err("Windows no asignó unidad al montar la ISO de PS3".into());
    };
    let root = PathBuf::from(format!("{letter}:\\"));
    let eboot = root.join("PS3_GAME").join("USRDIR").join("EBOOT.BIN");
    if !eboot.is_file() {
        dismount_ps3_iso(iso_path);
        return Err("la ISO no contiene PS3_GAME\\USRDIR\\EBOOT.BIN".into());
    }

    let mut head = [0u8; 4];
    let valid_magic = fs::File::open(&eboot)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && (&head == b"SCE\0" || &head == b"\x7FELF");
    if !valid_magic {
        dismount_ps3_iso(iso_path);
        return Err(
            "Esta ISO de PS3 está cifrada (volcado Redump sin clave). Descífrala antes con PS3 Disc Dumper o carga la carpeta desencriptada.".into(),
        );
    }

    let title_id = crate::detect::sfo_field(&root.join("PS3_GAME").join("PARAM.SFO"), "TITLE_ID");
    Ok(MountedPs3Iso { iso_path: iso_path.to_path_buf(), eboot_path: eboot, title_id })
}

#[cfg(not(windows))]
pub fn mount_ps3_iso(_iso_path: &Path) -> Result<MountedPs3Iso, String> {
    Err("El montaje automático de ISO PS3 solo está disponible en Windows".into())
}

#[cfg(windows)]
pub fn dismount_ps3_iso(iso_path: &Path) {
    use std::os::windows::process::CommandExt;
    let escaped = iso_path.to_string_lossy().replace('\'', "''");
    let script = format!("Dismount-DiskImage -ImagePath '{escaped}' -ErrorAction SilentlyContinue | Out-Null");
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(0x0800_0000)
        .status();
}

#[cfg(not(windows))]
pub fn dismount_ps3_iso(_iso_path: &Path) {}

fn upsert_yaml_sections(existing: &str, updates: &[(&str, &[(&str, &str)])]) -> String {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut preamble: Vec<String> = Vec::new();

    for raw in existing.lines() {
        let trimmed_end = raw.trim_end();
        let is_top_section = !trimmed_end.starts_with(' ')
            && !trimmed_end.starts_with('\t')
            && !trimmed_end.starts_with('#')
            && trimmed_end.ends_with(':')
            && trimmed_end.len() > 1;
        if is_top_section {
            let name = trimmed_end.trim_end_matches(':').to_owned();
            sections.push((name, Vec::new()));
        } else if let Some((_, lines)) = sections.last_mut() {
            lines.push(trimmed_end.to_owned());
        } else {
            preamble.push(trimmed_end.to_owned());
        }
    }

    for &(sec_name, kv) in updates {
        let idx = if let Some(pos) = sections.iter().position(|(n, _)| n == sec_name) {
            pos
        } else {
            sections.push((sec_name.to_owned(), Vec::new()));
            sections.len() - 1
        };
        let lines = &mut sections[idx].1;
        for &(key, val) in kv {
            let formatted = format!("  {key}: {val}");
            let prefix = format!("{key}:");
            if let Some(pos) = lines.iter().position(|l| l.trim_start().starts_with(&prefix)) {
                lines[pos] = formatted;
            } else {
                lines.push(formatted);
            }
        }
    }

    let mut out = String::new();
    for line in preamble {
        if !line.trim().is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    for (name, lines) in sections {
        out.push_str(&name);
        out.push_str(":\n");
        for line in lines {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_rpcs3_config_yaml_and_preserves_custom_keys() {
        let initial = "Video:\n  Renderer: OpenGL\n  CustomDebugFlag: 42\nCore:\n  PPU Threads: 2\n";
        let dir = std::env::temp_dir().join(format!("titanyx-rpcs3-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(dir.join("config")).unwrap();
        fs::write(dir.join("config").join("config.yml"), initial).unwrap();

        let perf = Rpcs3PerformanceConfig {
            resolution_scale_pct: 150,
            vsync: true,
            volume_pct: 80,
            language_spanish: true,
            embedded_window: true,
        };
        write_optimized_config(&dir, &perf).unwrap();
        let written = fs::read_to_string(dir.join("config").join("config.yml")).unwrap();
        assert!(written.contains("Renderer: Vulkan"));
        assert!(written.contains("Resolution Scale: 150"));
        assert!(written.contains("Language: Spanish"));
        assert!(written.contains("CustomDebugFlag: 42"), "no debe borrar claves previas: {written}");
        assert!(written.contains("PPU Threads: 2"));
        assert!(written.contains("Start games in fullscreen mode: false"));

        // Segunda escritura es idempotente.
        write_optimized_config(&dir, &perf).unwrap();
        let second = fs::read_to_string(dir.join("config").join("config.yml")).unwrap();
        assert_eq!(written, second);

        // Custom config por título conocido.
        ensure_game_custom_config(&dir, "BCUS-98174").unwrap();
        let custom = fs::read_to_string(dir.join("config").join("custom_configs").join("config_BCUS98174.yml")).unwrap();
        assert!(custom.contains("Write Color Buffers: true"));

        // Validación de archivo .rap de 16 bytes.
        let bad_rap = dir.join("bad.rap");
        fs::write(&bad_rap, b"short").unwrap();
        assert!(install_rap(&dir, &bad_rap).is_err());

        let good_rap = dir.join("UP0001-NPUB30001_00-TEST.rap");
        fs::write(&good_rap, [0xAAu8; 16]).unwrap();
        install_rap(&dir, &good_rap).unwrap();
        assert!(exdata_dir(&dir).join("UP0001-NPUB30001_00-TEST.rap").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
