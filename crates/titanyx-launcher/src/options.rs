//! Ajustes de Titanyx traducidos a las opciones de cada núcleo 3D.
//!
//! El usuario solo ve los ajustes de Titanyx. Para saber qué admite un núcleo,
//! lanza una partida con `RUST_LOG=opciones=debug` y mira `runner.log`.

use crate::System;

/// Lo que el usuario elige en Ajustes, común a todas las consolas 3D.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsPrefs {
    /// Múltiplo de la resolución original (1 = la de la consola).
    pub scale: u8,
    /// Adaptar a 16:9 los juegos que lo admiten.
    pub widescreen: bool,
    pub spanish: bool,
}

/// Opciones para un juego de `system`. `bios` es el fichero de BIOS de PS2.
pub fn core_options(
    system: System,
    prefs: GraphicsPrefs,
    bios: Option<&str>,
) -> Vec<(String, String)> {
    let mut out: Vec<(&str, String)> = Vec::new();
    match system {
        System::Ps2 => {
            // Con «Auto» el núcleo pediría Direct3D, que el runner no ofrece.
            out.push(("pcsx2_renderer", "OpenGL".into()));
            let scale = match prefs.scale {
                0 | 1 => "1x (Native)",
                2 => "2x",
                _ => "4x",
            };
            out.push(("pcsx2_upscale_multiplier", scale.into()));
            let widescreen = if prefs.widescreen {
                "enabled (16:9)"
            } else {
                "disabled"
            };
            out.push(("pcsx2_widescreen_hint", widescreen.into()));
            if let Some(bios) = bios {
                out.push(("pcsx2_bios", bios.into()));
            }
        }
        System::GameCube | System::Wii => {
            out.push(("dolphin_efb_scale", prefs.scale.clamp(1, 4).to_string()));
            out.push((
                "dolphin_language",
                if prefs.spanish { "4" } else { "1" }.into(),
            ));
            // Los avisos en pantalla del núcleo no son para el jugador.
            out.push(("dolphin_osd_enabled", "disabled".into()));
        }
        System::Ps3 => {
            let scale = match prefs.scale {
                0..=2 => "100",
                3 => "150",
                _ => "200",
            };
            out.push(("rpcs3_resolution_scale", scale.into()));
            out.push((
                "rpcs3_language",
                if prefs.spanish { "spanish" } else { "english" }.into(),
            ));
        }
        System::Ps4 => {
            out.push((
                "shadps4_console_language",
                if prefs.spanish { "3" } else { "1" }.into(),
            ));
        }
        System::Arcade | System::Nes | System::Snes | System::GameBoyAdvance | System::Ps1 => {}
    }
    out.into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(options: &[(String, String)], key: &str) -> Option<String> {
        options
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    #[test]
    fn translates_the_users_choices() {
        let prefs = GraphicsPrefs {
            scale: 2,
            widescreen: true,
            spanish: true,
        };
        let ps2 = core_options(System::Ps2, prefs, Some("SCPH-70012.bin"));
        assert_eq!(value(&ps2, "pcsx2_renderer").as_deref(), Some("OpenGL"));
        assert_eq!(
            value(&ps2, "pcsx2_upscale_multiplier").as_deref(),
            Some("2x")
        );
        assert_eq!(
            value(&ps2, "pcsx2_widescreen_hint").as_deref(),
            Some("enabled (16:9)")
        );
        assert_eq!(value(&ps2, "pcsx2_bios").as_deref(), Some("SCPH-70012.bin"));

        let wii = core_options(
            System::Wii,
            GraphicsPrefs {
                spanish: false,
                ..prefs
            },
            None,
        );
        assert_eq!(value(&wii, "dolphin_efb_scale").as_deref(), Some("2"));
        assert_eq!(value(&wii, "dolphin_language").as_deref(), Some("1"));
        assert!(core_options(System::Snes, prefs, None).is_empty());
    }
}
