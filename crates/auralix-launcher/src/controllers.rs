//! Sondeo de mandos con SDL3, solo antes de lanzar un emulador standalone.
//!
//! SDL se inicializa, enumera y se cierra en la misma llamada: el launcher no
//! retiene los dispositivos (algunos drivers HIDAPI, como el del DualSense,
//! los abren para identificarlos y entrarían en conflicto con el emulador).
//!
//! Debe llamarse desde el hilo que inicializó SDL por primera vez en el
//! proceso (el hilo de la UI).

/// Un mando visto por SDL, con el índice que usan PCSX2 y otros
/// emuladores SDL en sus bindings (`SDL-<index>/...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedPad {
    pub sdl_index: u32,
    pub name: String,
}

pub fn detect() -> Vec<DetectedPad> {
    match try_detect() {
        Ok(pads) => pads,
        Err(error) => {
            tracing::warn!(%error, "no se pudieron enumerar los mandos");
            Vec::new()
        }
    }
}

fn try_detect() -> Result<Vec<DetectedPad>, sdl3::Error> {
    let sdl = sdl3::init()?;
    let gamepads = sdl.gamepad()?;
    gamepads.update();

    let pads = gamepads
        .gamepads()?
        .into_iter()
        .enumerate()
        .map(|(position, id)| DetectedPad {
            // Igual que PCSX2: índice de jugador si SDL lo asignó; si no, orden de conexión.
            sdl_index: gamepads.player_index_for_id(id).map_or(position as u32, u32::from),
            name: gamepads.name_for_id(id).unwrap_or_else(|_| "Mando desconocido".to_owned()),
        })
        .collect();
    Ok(pads)
}
