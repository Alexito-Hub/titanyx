//! Migración del nombre anterior del producto («Auralix») a «Titanyx».
//!
//! Antes: `%APPDATA%\Auralix\Auralix\data`. Ahora: `%APPDATA%\Auralix\Titanyx\data`
//! (Auralix es la empresa y Titanyx, el producto).
//!
//! La carpeta se **mueve** (mismo disco: instantáneo y sin duplicar los
//! juegos de la bóveda) y después se corrigen las rutas absolutas guardadas
//! en la base de datos y en los ficheros de configuración. Si no se puede
//! mover (por ejemplo, la versión anterior sigue abierta), se usa la carpeta
//! antigua tal cual: nunca se pierde nada.

use std::path::{Path, PathBuf};

use titanyx_library::Catalog;

/// Ficheros de configuración que pueden contener rutas absolutas.
const TEXT_EXTS: &[&str] = &["toml", "json", "ini", "cfg"];
const MAX_TEXT_BYTES: u64 = 1024 * 1024;

/// Carpeta de datos que debe usar el launcher, migrando la antigua si hace falta.
pub fn resolve_data_dir() -> anyhow::Result<PathBuf> {
    // Pruebas con otra carpeta, sin tocar la biblioteca ni las partidas del usuario.
    if let Some(dir) = std::env::var_os(titanyx_ipc::DATA_DIR_VAR) {
        return Ok(PathBuf::from(dir));
    }
    let current = directories::ProjectDirs::from("dev", "Auralix", "Titanyx")
        .ok_or_else(|| anyhow::anyhow!("sin directorio de usuario"))?;
    let new_data = current.data_dir().to_path_buf();
    let Some(legacy) = directories::ProjectDirs::from("dev", "Auralix", "Auralix") else {
        return Ok(new_data);
    };
    let old_data = legacy.data_dir().to_path_buf();
    // El «raíz» de cada proyecto (contiene `data` y, si existiera, `config`).
    let (Some(old_root), Some(new_root)) = (old_data.parent(), new_data.parent()) else {
        return Ok(new_data);
    };
    match migrate_between(old_root, new_root) {
        Ok(true) => {
            tracing::info!(desde = %old_root.display(), hacia = %new_root.display(), "datos migrados de Auralix a Titanyx")
        }
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(%error, "no se pudo mover la carpeta antigua; se sigue usando hasta el próximo inicio");
            return Ok(old_data);
        }
    }
    Ok(new_data)
}

/// Mueve `old_root` a `new_root` si procede y corrige rutas. `Ok(false)` si
/// no había nada que migrar.
pub fn migrate_between(old_root: &Path, new_root: &Path) -> anyhow::Result<bool> {
    let library = |root: &Path| root.join("data").join("library.sqlite");
    if !old_root.exists() || library(new_root).exists() {
        return Ok(false);
    }
    if new_root.exists() {
        // La carpeta nueva ya existe pero sin biblioteca (p. ej. solo con el
        // registro del runner): se fusiona la antigua dentro, sin pisar nada.
        merge_into(old_root, new_root)?;
        let _ = std::fs::remove_dir_all(old_root); // solo queda lo que estaba duplicado
    } else {
        if let Some(parent) = new_root.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(old_root, new_root)?;
    }

    let old = old_root.to_string_lossy().into_owned();
    let new = new_root.to_string_lossy().into_owned();
    let variants = [
        (old.clone(), new.clone()),
        (old.replace('\\', "/"), new.replace('\\', "/")),
    ];

    // Base de datos: todas las rutas absolutas guardadas.
    let catalog_path = new_root.join("data").join("library.sqlite");
    if catalog_path.exists() {
        let catalog = Catalog::open(&catalog_path)?;
        let mut changed = 0;
        for (from, to) in &variants {
            changed += catalog.rewrite_path_prefix(from, to)?;
        }
        tracing::info!(valores = changed, "rutas de la biblioteca actualizadas");
    }

    // Configuración: ajustes, emuladores y sus INI con rutas absolutas.
    let mut files = 0;
    for entry in walkdir::WalkDir::new(new_root)
        .max_depth(6)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        let is_text = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| TEXT_EXTS.contains(&e.to_ascii_lowercase().as_str()));
        if !entry.file_type().is_file()
            || !is_text
            || entry.metadata().map_or(true, |m| m.len() > MAX_TEXT_BYTES)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let mut updated = text.clone();
        for (from, to) in &variants {
            updated = updated.replace(from.as_str(), to.as_str());
            // En TOML/JSON las barras invertidas van escapadas (`\\`).
            updated = updated.replace(&from.replace('\\', "\\\\"), &to.replace('\\', "\\\\"));
        }
        if updated != text {
            std::fs::write(path, updated)?;
            files += 1;
        }
    }
    tracing::info!(ficheros = files, "configuración actualizada");
    Ok(true)
}

/// Mueve cada elemento de `from` a `into` (recursivo en carpetas que existen
/// en ambos lados). Lo que ya existe en `into` se respeta.
fn merge_into(from: &Path, into: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(into)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = into.join(entry.file_name());
        if !target.exists() {
            std::fs::rename(entry.path(), &target)?;
        } else if entry.file_type()?.is_dir() && target.is_dir() {
            merge_into(&entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_data_and_rewrites_paths() {
        let base = std::env::temp_dir().join(format!("titanyx-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old_root = base.join("Auralix").join("Auralix");
        let new_root = base.join("Auralix").join("Titanyx");
        let old_data = old_root.join("data");
        std::fs::create_dir_all(old_data.join("games").join("ps1")).unwrap();
        let game = old_data.join("games").join("ps1").join("Juego_100%.cue");
        std::fs::write(&game, "FILE").unwrap();

        // Biblioteca con una ruta absoluta y un ajuste con ruta escapada (TOML).
        {
            let catalog = Catalog::open(&old_data.join("library.sqlite")).unwrap();
            catalog.add_folder(&old_data.join("games")).unwrap();
        }
        let escaped = old_data
            .join("emulators")
            .to_string_lossy()
            .replace('\\', "\\\\");
        std::fs::write(
            old_data.join("settings.toml"),
            format!("ruta = \"{escaped}\"\n"),
        )
        .unwrap();

        assert!(migrate_between(&old_root, &new_root).unwrap());
        assert!(!old_root.exists(), "la carpeta antigua se movió");
        let new_data = new_root.join("data");
        assert!(
            new_data
                .join("games")
                .join("ps1")
                .join("Juego_100%.cue")
                .exists(),
            "los juegos siguen ahí"
        );

        let catalog = Catalog::open(&new_data.join("library.sqlite")).unwrap();
        assert_eq!(catalog.folders().unwrap(), [new_data.join("games")]);
        let settings = std::fs::read_to_string(new_data.join("settings.toml")).unwrap();
        assert!(
            settings.contains("Titanyx") && !settings.contains("Auralix\\\\Auralix"),
            "{settings}"
        );

        // Segunda ejecución: no hay nada que migrar.
        assert!(!old_root.exists());
        assert!(!migrate_between(&old_root, &new_root).unwrap());
        drop(catalog);
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn merges_when_new_folder_only_has_runner_logs() {
        let base = std::env::temp_dir().join(format!("titanyx-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old_root = base.join("Auralix").join("Auralix");
        let new_root = base.join("Auralix").join("Titanyx");
        std::fs::create_dir_all(old_root.join("data").join("games")).unwrap();
        std::fs::write(
            old_root.join("data").join("games").join("juego.sfc"),
            b"rom",
        )
        .unwrap();
        Catalog::open(&old_root.join("data").join("library.sqlite")).unwrap();
        // El runner ya creó la carpeta nueva con su registro.
        std::fs::create_dir_all(new_root.join("data").join("logs")).unwrap();
        std::fs::write(
            new_root.join("data").join("logs").join("runner.log"),
            b"log",
        )
        .unwrap();

        assert!(migrate_between(&old_root, &new_root).unwrap());
        assert!(new_root.join("data").join("library.sqlite").exists());
        assert!(
            new_root
                .join("data")
                .join("games")
                .join("juego.sfc")
                .exists()
        );
        assert!(
            new_root
                .join("data")
                .join("logs")
                .join("runner.log")
                .exists(),
            "lo nuevo se conserva"
        );
        assert!(!old_root.exists());
        std::fs::remove_dir_all(&base).ok();
    }
}
