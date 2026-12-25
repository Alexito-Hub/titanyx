//! Importación local por usuario, antes de abrir la interfaz desde el instalador.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use titanyx_launcher::ps2;

pub fn import(data: &Path, installer_files: Option<&Path>) {
    if let Some(root) = installer_files {
        import_folder(data, root);
    }
    // Las pruebas con directorios aislados nunca leen el perfil real.
    if std::env::var_os(titanyx_ipc::DATA_DIR_VAR).is_some() {
        return;
    }
    if let Some(user) = directories::UserDirs::new()
        && let Some(docs) = user.document_dir()
    {
        import_folder(data, &docs.join("Titanyx-BIOS"));
        import_ps2(data, &docs.join("PCSX2/bios"));
    }
    if let Some(base) = directories::BaseDirs::new() {
        let cfg = base.config_dir();
        import_ps2(data, &cfg.join("PCSX2/bios"));
        import_folder(data, &cfg.join("RetroArch/system"));
        import_modules(data, &cfg.join("shadPS4/sys_modules"));
    }
}

// Una copia incompleta nunca debe sustituir un archivo del usuario.
fn copy_new(source: &Path, target: &Path, valid: impl FnOnce(&[u8]) -> bool) -> io::Result<()> {
    if target.try_exists()? || !source.symlink_metadata()?.is_file() {
        return Ok(());
    }
    let file = File::open(source)?;
    let size = file.metadata()?.len();
    if size == 0 || size > 32 * 1024 * 1024 {
        return Ok(());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size || !valid(&bytes) {
        return Ok(());
    }
    fs::create_dir_all(target.parent().unwrap())?;
    let mut out = File::create_new(target)?;
    if let Err(err) = out.write_all(&bytes).and_then(|_| out.flush()) {
        drop(out);
        let _ = fs::remove_file(target);
        return Err(err);
    }
    Ok(())
}

fn import_folder(data: &Path, root: &Path) {
    let system = data.join("system");
    for (name, len) in [
        ("scph1001.bin", 524288),
        ("scph5500.bin", 524288),
        ("scph5501.bin", 524288),
        ("scph5502.bin", 524288),
        ("gba_bios.bin", 16384),
    ] {
        let _ = copy_new(&root.join(name), &system.join(name), |b| b.len() == len);
    }
    for dir in ["system", "system/fbneo", "system/mame", "games/arcade"] {
        let _ = copy_new(
            &root.join("neogeo.zip"),
            &data.join(dir).join("neogeo.zip"),
            |b| b.starts_with(b"PK\x03\x04"),
        );
    }
    for dir in [root.join("ps2"), root.join("pcsx2/bios"), root.to_owned()] {
        import_ps2(data, &dir);
    }
    import_modules(data, &root.join("sys_modules"));
}

fn import_ps2(data: &Path, src: &Path) {
    let dest = ps2::bios_dir(&data.join("emulators"));
    if ps2::find_bios(&dest).is_some() {
        return;
    }
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "bin" | "rom" | "rom0") || !ps2::is_bios_candidate(&path) {
            continue;
        }
        let target = dest.join(path.file_name().unwrap());
        let _ = copy_new(&path, &target, |b| {
            matches!(b.len(), 4_194_304 | 8_388_608)
                && b.windows(6).any(|w| w == b"ROMDIR")
                && b.windows(6).any(|w| w == b"ROMVER")
        });
        if target.is_file() {
            break;
        }
    }
}

fn import_modules(data: &Path, src: &Path) {
    let dest = data.join("emulators/shadPS4/sys_modules");
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_ascii_lowercase();
        if lower.starts_with("libsce") && lower.ends_with(".sprx") {
            let _ = copy_new(&entry.path(), &dest.join(name), |b| {
                b.starts_with(b"\x7fELF")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_supported_files_without_replacing_user_data() {
        let temp = std::env::temp_dir().join(format!("titanyx-sys-{}", std::process::id()));
        let src = temp.join("Titanyx-BIOS");
        let data = temp.join("data");
        fs::create_dir_all(src.join("sys_modules")).unwrap();
        fs::write(src.join("sys_modules/libSceFont.sprx"), b"\x7fELFtest").unwrap();
        fs::write(src.join("sys_modules/libSceFake.sprx"), b"MZ").unwrap();
        fs::write(src.join("gba_bios.bin"), vec![1; 16384]).unwrap();
        fs::write(src.join("scph5501.bin"), vec![2; 524288]).unwrap();
        fs::write(src.join("scph5502.bin"), b"bad").unwrap();
        fs::write(src.join("neogeo.zip"), b"PK\x03\x04test").unwrap();
        let mut bios = vec![0; 4194304];
        fs::write(src.join("a.bin"), &bios).unwrap();
        bios[..12].copy_from_slice(b"ROMDIRROMVER");
        fs::write(src.join("b.rom0"), &bios).unwrap();
        import_folder(&data, &src);
        assert_eq!(
            ps2::find_bios(&ps2::bios_dir(&data.join("emulators"))).as_deref(),
            Some("b.rom0")
        );
        assert!(data.join("system/scph5501.bin").is_file());
        assert!(!data.join("system/scph5502.bin").exists());
        assert!(data.join("system/fbneo/neogeo.zip").is_file());
        assert!(
            data.join("emulators/shadPS4/sys_modules/libSceFont.sprx")
                .exists()
        );
        assert!(
            !data
                .join("emulators/shadPS4/sys_modules/libSceFake.sprx")
                .exists()
        );
        fs::write(src.join("a.bin"), &bios).unwrap();
        fs::write(src.join("gba_bios.bin"), vec![2; 16384]).unwrap();
        import_folder(&data, &src);
        assert!(!data.join("emulators/pcsx2/bios/a.bin").exists());
        assert_eq!(
            fs::read(data.join("system/gba_bios.bin")).unwrap(),
            vec![1; 16384]
        );
        fs::remove_dir_all(temp).unwrap();
    }
}
