//! `emulators.toml`: rutas y argumentos de los emuladores standalone.
//!
//! Los argumentos por defecto corresponden a las CLI documentadas de cada
//! proyecto, pero cambian entre versiones: todo es editable por el usuario.
//! `{rom}` se sustituye por la ruta del juego.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Emulator;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StandaloneConfig {
    /// Ruta al ejecutable, o solo su nombre si está en el PATH.
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl StandaloneConfig {
    fn new(program: &str, args: &[&str]) -> Self {
        Self { program: program.into(), args: args.iter().map(|a| (*a).to_owned()).collect() }
    }

    pub fn args_for(&self, rom: &Path) -> Vec<String> {
        let rom = rom.to_string_lossy();
        self.args.iter().map(|a| a.replace("{rom}", &rom)).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pcsx2Config {
    #[serde(flatten)]
    pub launch: StandaloneConfig,
    /// Escribir la sección `[Pad1..2]` de `PCSX2.ini` con los mandos SDL detectados.
    pub manage_controllers: bool,
    /// Carpeta `inis` de PCSX2. Vacío = detección automática (portable o Documentos).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inis_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulatorsConfig {
    pub pcsx2: Pcsx2Config,
    pub dolphin: StandaloneConfig,
    pub rpcs3: StandaloneConfig,
    pub shadps4: StandaloneConfig,
}

impl Default for EmulatorsConfig {
    fn default() -> Self {
        Self {
            pcsx2: Pcsx2Config {
                // -batch: PCSX2 se cierra al terminar el juego.
                // -nogui: oculta la ventana principal. -fastboot: salta intro de BIOS directo al juego.
                launch: StandaloneConfig::new(
                    "pcsx2-qt",
                    &["-batch", "-nogui", "-fullscreen", "-fastboot", "--", "{rom}"],
                ),
                manage_controllers: true,
                inis_dir: None,
            },
            dolphin: StandaloneConfig::new(
                "Dolphin",
                &[
                    "--batch",
                    "--config=Dolphin.Display.Fullscreen=True",
                    "--config=Dolphin.Interface.ConfirmStop=False",
                    "--config=Dolphin.Interface.UsePanicHandlers=False",
                    "--config=Dolphin.Analytics.Enabled=False",
                    "--config=Dolphin.Analytics.PermissionAsked=True",
                    "--config=Dolphin.General.AutoUpdateTrack=",
                    "--exec={rom}",
                ],
            ),
            // {rom}: EBOOT.BIN o carpeta del juego.
            rpcs3: StandaloneConfig::new("rpcs3", &["--no-gui", "--fullscreen", "{rom}"]),
            // {rom}: eboot.bin del juego instalado.
            shadps4: StandaloneConfig::new("shadPS4", &["--fullscreen", "true", "--game", "{rom}"]),
        }
    }
}

impl EmulatorsConfig {
    /// Lee el fichero; si no existe, lo crea con los valores por defecto.
    /// También actualiza argumentos de versiones anteriores si siguen siendo los de serie.
    pub fn load_or_create(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let mut config: Self = toml::from_str(&text)?;
                let mut changed = false;
                let legacy_pcsx2: [&str; 5] = ["-batch", "-nogui", "-fullscreen", "--", "{rom}"];
                if config.pcsx2.launch.args.iter().map(String::as_str).eq(legacy_pcsx2) {
                    config.pcsx2.launch.args = Self::default().pcsx2.launch.args;
                    changed = true;
                }
                let legacy_dolphin: [&str; 4] = [
                    "--batch",
                    "--config=Dolphin.Display.Fullscreen=True",
                    "--config=Dolphin.Interface.ConfirmStop=False",
                    "--exec={rom}",
                ];
                if config.dolphin.args.iter().map(String::as_str).eq(legacy_dolphin) {
                    config.dolphin.args = Self::default().dolphin.args;
                    changed = true;
                }
                if changed {
                    let _ = std::fs::write(path, toml::to_string_pretty(&config)?);
                }
                Ok(config)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let config = Self::default();
                std::fs::write(path, toml::to_string_pretty(&config)?)?;
                tracing::info!(path = %path.display(), "emulators.toml creado con valores por defecto");
                Ok(config)
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn get(&self, emulator: Emulator) -> &StandaloneConfig {
        match emulator {
            Emulator::Pcsx2 => &self.pcsx2.launch,
            Emulator::Dolphin => &self.dolphin,
            Emulator::Rpcs3 => &self.rpcs3,
            Emulator::ShadPs4 => &self.shadps4,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("emulators.toml no válido: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("no se pudo serializar la configuración: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrips() {
        let text = toml::to_string_pretty(&EmulatorsConfig::default()).unwrap();
        let parsed: EmulatorsConfig = toml::from_str(&text).unwrap();
        assert!(parsed.pcsx2.manage_controllers);
        assert_eq!(parsed.dolphin.args.last().unwrap(), "--exec={rom}");
    }

    #[test]
    fn substitutes_rom() {
        let config = EmulatorsConfig::default();
        let args = config.rpcs3.args_for(Path::new("C:/ps3/GAME/EBOOT.BIN"));
        assert_eq!(args, ["--no-gui", "--fullscreen", "C:/ps3/GAME/EBOOT.BIN"]);
    }
}
