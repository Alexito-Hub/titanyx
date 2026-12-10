//! Sondeo real de mandos con SDL3 (lista lo conectado en esta máquina).
//!
//! ```text
//! cargo test -p titanyx-launcher --test controllers -- --ignored --nocapture
//! ```

#[test]
#[ignore = "depende del hardware conectado"]
fn lists_connected_gamepads() {
    let pads = titanyx_launcher::controllers::detect();
    println!("mandos detectados: {}", pads.len());
    for pad in &pads {
        println!("  SDL-{} → {}", pad.sdl_index, pad.name);
    }
    // Lo que PCSX2 recibiría con estos mandos.
    let ini = titanyx_launcher::pcsx2::apply_controllers("[InputSources]\nKeyboard = true\n", &pads);
    println!("--- PCSX2.ini resultante ---\n{ini}");
}
