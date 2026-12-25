//! Datos de PS3: firmware, juegos instalados, licencias y paquetes.
//!
//! El núcleo los busca en `rpcs3/` dentro de `emulators/`, la carpeta del
//! RPCS3 de versiones anteriores: lo que ya estuviera instalado sigue ahí.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn rpcs3_dir_from_exe(program: &Path) -> Option<PathBuf> {
    program
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// Firmware oficial que el núcleo instala en su primer arranque.
pub fn firmware_package(emulators_dir: &Path) -> PathBuf {
    emulators_dir.join("PS3UPDAT.PUP")
}

/// ¿Hay firmware instalado, o descargado y listo para instalarse?
pub fn has_firmware(emulators_dir: &Path) -> bool {
    emulators_dir
        .join("rpcs3")
        .join("dev_flash")
        .join("vsh")
        .join("module")
        .join("vsh.self")
        .is_file()
        || firmware_package(emulators_dir).is_file()
}

pub fn hdd_games_dir(rpcs3_dir: &Path) -> PathBuf {
    rpcs3_dir.join("dev_hdd0").join("game")
}

pub fn exdata_dir(rpcs3_dir: &Path) -> PathBuf {
    rpcs3_dir
        .join("dev_hdd0")
        .join("home")
        .join("00000001")
        .join("exdata")
}

/// Guarda un `PS3UPDAT.PUP` que aporta el usuario.
pub fn install_firmware_file(emulators_dir: &Path, pup: &Path) -> Result<(), String> {
    let mut magic = [0u8; 5];
    fs::File::open(pup)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
        .map_err(|e| format!("no se pudo leer el firmware: {e}"))?;
    if &magic != b"SCEUF" {
        return Err("ese archivo no es un firmware de PS3 (PS3UPDAT.PUP)".into());
    }
    fs::create_dir_all(emulators_dir).map_err(|e| e.to_string())?;
    fs::copy(pup, firmware_package(emulators_dir))
        .map_err(|e| format!("no se pudo guardar el firmware: {e}"))?;
    Ok(())
}

/// Instala un paquete `.pkg` de PS3 (juego digital, actualización o DLC) en `dev_hdd0`,
/// con RPCS3 en segundo plano y sin ventana.
pub fn install_pkg(rpcs3_exe: &Path, pkg_path: &Path) -> Result<(), String> {
    let dir = rpcs3_dir_from_exe(rpcs3_exe).ok_or_else(|| "ruta de RPCS3 inválida".to_owned())?;
    ensure_silent_gui(&dir);
    let mut cmd = Command::new(rpcs3_exe);
    cmd.args(["--no-gui", "--installpkg"])
        .arg(pkg_path)
        .current_dir(&dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("no se pudo ejecutar RPCS3: {e}"))?;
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

fn ensure_silent_gui(rpcs3_dir: &Path) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_licenses_and_firmware() {
        let dir = std::env::temp_dir().join(format!("titanyx-ps3-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let bad_rap = dir.join("bad.rap");
        fs::write(&bad_rap, b"short").unwrap();
        assert!(install_rap(&dir, &bad_rap).is_err());
        let good_rap = dir.join("UP0001-NPUB30001_00-TEST.rap");
        fs::write(&good_rap, [0xAAu8; 16]).unwrap();
        install_rap(&dir, &good_rap).unwrap();
        assert!(
            exdata_dir(&dir)
                .join("UP0001-NPUB30001_00-TEST.rap")
                .is_file()
        );

        let emulators = dir.join("emulators");
        let pup = dir.join("descargado.pup");
        fs::write(&pup, b"otra cosa").unwrap();
        assert!(install_firmware_file(&emulators, &pup).is_err());
        assert!(!has_firmware(&emulators));
        fs::write(&pup, b"SCEUF\0\0\0").unwrap();
        install_firmware_file(&emulators, &pup).unwrap();
        assert!(has_firmware(&emulators));

        let _ = fs::remove_dir_all(&dir);
    }
}
