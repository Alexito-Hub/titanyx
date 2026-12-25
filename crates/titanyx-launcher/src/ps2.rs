//! BIOS de PS2: la aporta el usuario y se guarda una copia.
//!
//! El núcleo la busca en `pcsx2/bios` dentro de `emulators/`, la misma carpeta
//! que usaba el PCSX2 de versiones anteriores: las BIOS y las tarjetas de
//! memoria (`pcsx2/memcards`) siguen valiendo sin copiar nada.

use std::path::{Path, PathBuf};

/// Tamaño de una BIOS de PS2 volcada (ROM0). Algunas revisiones ocupan el doble.
const BIOS_MIN: u64 = 4 * 1024 * 1024;
const BIOS_MAX: u64 = 8 * 1024 * 1024;
/// Ficheros que acompañan a un volcado de BIOS pero no lo son.
const BIOS_COMPANIONS: &[&str] = &["nvm", "mec", "rom1", "rom2", "erom", "diff", "ini", "txt"];

/// Carpeta de BIOS dentro de la de datos de los núcleos (`emulators/`).
pub fn bios_dir(emulators_dir: &Path) -> PathBuf {
    emulators_dir.join("pcsx2").join("bios")
}

/// ¿Parece un volcado de BIOS de PS2? Solo se mira el tamaño y la extensión:
/// la validación real la hace el núcleo al arrancar.
pub fn is_bios_candidate(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if BIOS_COMPANIONS.contains(&ext.as_str()) {
        return false;
    }
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && (BIOS_MIN..=BIOS_MAX).contains(&m.len()))
}

/// Fichero de BIOS que se usa: el primer volcado válido de la carpeta.
pub fn find_bios(bios_dir: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(bios_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| is_bios_candidate(&entry.path()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Copia o extrae la BIOS que aporta el usuario a la carpeta de Titanyx (una sola vez:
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
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "nombre de archivo inválido",
            )
        })?;
    std::fs::create_dir_all(bios_dir)?;
    copy_file_atomic(source, &bios_dir.join(&name))?;
    Ok(name)
}

fn install_bios_archive(archive: &Path, ext: &str, bios_dir: &Path) -> std::io::Result<String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage =
        std::env::temp_dir().join(format!("titanyx-ps2bios-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&stage)?;

    let outcome = (|| -> std::io::Result<String> {
        if ext == "zip" {
            let file = std::fs::File::open(archive)?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("ZIP inválido: {e}"),
                )
            })?;
            zip.extract(&stage).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("error extrayendo ZIP: {e}"),
                )
            })?;
        } else {
            sevenz_rust2::decompress_file(archive, &stage).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("error extrayendo 7z: {e}"),
                )
            })?;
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
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "nvm" | "mec" | "rom1" | "rom2" | "erom"
                )
            }) {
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
        installed_names.into_iter().next().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "sin BIOS instalada")
        })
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
        dirs.push(
            cfg.join("RetroArch")
                .join("system")
                .join("pcsx2")
                .join("bios"),
        );
    }
    for dir in dirs {
        if dir == bios_dir || !dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    matches!(ext.to_ascii_lowercase().as_str(), "bin" | "rom" | "rom0")
                })
                && is_bios_candidate(&p)
                && let Ok(name) = install_bios(&p, bios_dir)
            {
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

/// Configura el idioma de la BIOS PS2 en su fichero `.nvm` (1024 bytes) a Español (`0x03`)
/// o Inglés (`0x01`) con el checksum exacto de Sony, evitando que la BIOS arranque en inglés.
pub fn ensure_bios_language(
    bios_dir: &Path,
    bios_file: &str,
    spanish: bool,
) -> std::io::Result<()> {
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
        nvm[0x180..0x18C]
            .copy_from_slice(&[0x41, 0x41, 0x73, 0x70, 0x61, 0x41, 0x4D, 0, 0, 0, 0, 0]);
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
            block.copy_from_slice(&[
                0x30,
                0x20 | (lang_code & 0x1F),
                0x81,
                0x0E,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ]);
        } else {
            block[1] = (block[1] & !0x1F) | (lang_code & 0x1F);
        }
        let sum = block[..15].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        block[15] = sum;
    }

    nvm != before.as_slice()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bios_is_copied_and_found() {
        let tmp = std::env::temp_dir().join(format!("titanyx-ps2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let bios_dir = bios_dir(&tmp);
        assert_eq!(bios_dir, tmp.join("pcsx2").join("bios"));
        assert_eq!(find_bios(&bios_dir), None, "sin BIOS no se lanza");

        let downloads = tmp.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let small = downloads.join("nota.bin");
        std::fs::write(&small, b"no").unwrap();
        assert!(
            install_bios(&small, &bios_dir).is_err(),
            "un archivo pequeño no es una BIOS"
        );

        let dump = downloads.join("SCPH-70012.bin");
        std::fs::write(&dump, vec![0u8; BIOS_MIN as usize]).unwrap();
        assert_eq!(install_bios(&dump, &bios_dir).unwrap(), "SCPH-70012.bin");
        std::fs::remove_file(&dump).unwrap();
        assert_eq!(
            find_bios(&bios_dir).as_deref(),
            Some("SCPH-70012.bin"),
            "la copia sobrevive al original"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn patches_ps2_nvm_language_to_spanish_with_valid_checksum() {
        let mut nvm = vec![0u8; 1024];
        nvm[0x2C0..0x2D0].copy_from_slice(&[
            0x30, 0x21, 0x81, 0x0E, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE0,
        ]);
        assert!(patch_nvm_language(&mut nvm, 0x03));
        assert_eq!(nvm[0x2C1], 0x23);
        assert_eq!(nvm[0x2CF], 0xE2);
        assert_eq!(nvm[0x311], 0x23);
        assert_eq!(nvm[0x31F], 0xE2);
        assert!(!patch_nvm_language(&mut nvm, 0x03), "idempotente");
    }
}
