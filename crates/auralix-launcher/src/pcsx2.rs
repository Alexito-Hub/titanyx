//! Configuración automática de mandos en `PCSX2.ini` (PCSX2 Qt 2.x).
//!
//! Solo se tocan las claves de botones/ejes de `[Pad1]`/`[Pad2]` y
//! `[InputSources] SDL`; el resto del fichero (y los demás ajustes de esas
//! secciones, como zonas muertas) se conserva tal cual. Antes de la primera
//! modificación se guarda una copia `PCSX2.ini.auralix-bak`.
//!
//! Los nombres de los bindings (`SDL-0/A`, `SDL-0/+LeftTrigger`…) son los del
//! mapeo automático de PCSX2. Si una versión futura los cambia, basta con
//! editar [`BINDINGS`].

use std::path::{Path, PathBuf};

use crate::config::Pcsx2Config;
use crate::controllers::DetectedPad;

/// PCSX2 tiene dos puertos sin multitap.
pub const MAX_PADS: usize = 2;

/// (clave de PCSX2, control SDL) para un DualShock 2.
const BINDINGS: &[(&str, &str)] = &[
    ("Up", "DPadUp"),
    ("Right", "DPadRight"),
    ("Down", "DPadDown"),
    ("Left", "DPadLeft"),
    ("Triangle", "Y"),
    ("Circle", "B"),
    ("Cross", "A"),
    ("Square", "X"),
    ("Select", "Back"),
    ("Start", "Start"),
    ("L1", "LeftShoulder"),
    ("L2", "+LeftTrigger"),
    ("R1", "RightShoulder"),
    ("R2", "+RightTrigger"),
    ("L3", "LeftStick"),
    ("R3", "RightStick"),
    ("Analog", "Guide"),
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

/// Requiere que PCSX2 se haya ejecutado al menos una vez (asistente inicial
/// con BIOS): si `PCSX2.ini` no existe, no se crea uno parcial.
pub fn write_controller_config(inis_dir: &Path, pads: &[DetectedPad]) -> std::io::Result<()> {
    let ini_path = inis_dir.join("PCSX2.ini");
    let original = std::fs::read_to_string(&ini_path)?;

    let backup = inis_dir.join("PCSX2.ini.auralix-bak");
    if !backup.exists() {
        std::fs::write(&backup, &original)?;
    }

    let updated = apply_controllers(&original, pads);
    if updated != original {
        // Escritura atómica: PCSX2 nunca ve un fichero a medias.
        let temp = inis_dir.join("PCSX2.ini.auralix-tmp");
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
        assert!(out.contains("Cross = SDL-0/A\r\n"));
        assert!(!out.contains("Keyboard/X"));
        assert!(out.contains("L2 = SDL-0/+LeftTrigger\r\n"));
        assert!(!out.contains("[Pad2]"));
    }

    #[test]
    fn creates_second_port_and_caps_at_two() {
        let out = apply_controllers(SAMPLE, &[pad(0), pad(1), pad(2)]);
        assert!(out.contains("[Pad2]"));
        assert!(out.contains("Cross = SDL-1/A"));
        assert!(!out.contains("[Pad3]"));
        assert!(!out.contains("SDL-2/"));
    }

    #[test]
    fn idempotent() {
        let once = apply_controllers(SAMPLE, &[pad(0)]);
        assert_eq!(apply_controllers(&once, &[pad(0)]), once);
    }
}
