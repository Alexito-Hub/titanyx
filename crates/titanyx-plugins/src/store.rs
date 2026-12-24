//! Plugins instalados en `data/plugins/<id>/plugin.toml`.
//!
//! Antes de escribir nada se comprueba, en este orden: tamaño, `sha256`
//! contra el índice firmado, que el `id` y la versión coinciden con el
//! índice, la validación completa y la compatibilidad con esta versión de
//! Titanyx. La escritura es atómica.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::registry::{IndexEntry, RegistryIndex};
use crate::{Manifest, ParseOutcome, is_valid_id, parse_and_validate};

/// Un `plugin.toml` nunca necesita más: es un fichero de texto.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("el plugin ocupa más de lo permitido")]
    TooLarge,
    #[error("el fichero descargado no coincide con el sha256 del índice firmado")]
    ChecksumMismatch,
    #[error("el plugin no es válido: {0}")]
    Invalid(String),
    #[error("el plugin dice ser {found}, pero el índice publica {expected}")]
    Mismatch { expected: String, found: String },
    #[error("necesita Titanyx {required}; esta versión es {current}")]
    Incompatible { required: String, current: String },
    #[error("identificador de plugin no válido")]
    BadId,
}

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Plugins instalados y todavía válidos (uno manipulado en disco se ignora).
    pub fn list(&self) -> Vec<InstalledPlugin> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut plugins: Vec<InstalledPlugin> = entries
            .flatten()
            .filter_map(|entry| {
                let dir = entry.path();
                let text = std::fs::read_to_string(dir.join("plugin.toml")).ok()?;
                let manifest = parse_and_validate(&text).ok()?;
                (entry.file_name().to_string_lossy() == manifest.id)
                    .then_some(InstalledPlugin { manifest, dir })
            })
            .collect();
        plugins.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        plugins
    }

    pub fn get(&self, id: &str) -> Option<InstalledPlugin> {
        self.list().into_iter().find(|p| p.manifest.id == id)
    }

    pub fn install(
        &self,
        entry: &IndexEntry,
        bytes: &[u8],
        titanyx: &semver::Version,
    ) -> Result<InstalledPlugin, StoreError> {
        if !is_valid_id(&entry.id) {
            return Err(StoreError::BadId);
        }
        if bytes.len() > MAX_MANIFEST_BYTES || bytes.len() as u64 != entry.size {
            return Err(StoreError::TooLarge);
        }
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !digest.eq_ignore_ascii_case(&entry.sha256) {
            return Err(StoreError::ChecksumMismatch);
        }
        let text =
            std::str::from_utf8(bytes).map_err(|_| StoreError::Invalid("no es UTF-8".into()))?;
        let manifest = parse_and_validate(text).map_err(|ParseOutcome::Invalid(issues)| {
            StoreError::Invalid(
                issues
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        })?;
        if manifest.id != entry.id || manifest.version != entry.version {
            return Err(StoreError::Mismatch {
                expected: format!("{}@{}", entry.id, entry.version),
                found: format!("{}@{}", manifest.id, manifest.version),
            });
        }
        if !manifest.min_titanyx.matches(titanyx) {
            return Err(StoreError::Incompatible {
                required: manifest.min_titanyx.to_string(),
                current: titanyx.to_string(),
            });
        }

        let dir = self.root.join(&manifest.id);
        std::fs::create_dir_all(&dir)?;
        let temp = dir.join("plugin.toml.tmp");
        std::fs::write(&temp, bytes)?;
        std::fs::rename(&temp, dir.join("plugin.toml"))?;
        Ok(InstalledPlugin { manifest, dir })
    }

    pub fn remove(&self, id: &str) -> Result<(), StoreError> {
        if !is_valid_id(id) {
            return Err(StoreError::BadId);
        }
        let dir = self.root.join(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    /// Desinstala lo que el registro haya retirado. Devuelve los ids quitados.
    pub fn remove_revoked(&self, index: &RegistryIndex) -> Vec<String> {
        self.list()
            .into_iter()
            .filter(|p| index.is_revoked(&p.manifest.id, &p.manifest.version))
            .filter_map(|p| self.remove(&p.manifest.id).ok().map(|()| p.manifest.id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEME: &str = r##"id = "dev.auralix.tema"
name = "Tema"
version = "1.0.0"
min-titanyx = "0.1"
[theme]
accent = "#2FD3C5"
background = "#0E1016"
surface = "#1A1E29"
text = "#EEF1F6"
muted = "#8C95A8"
"##;

    fn entry_for(bytes: &[u8]) -> IndexEntry {
        IndexEntry {
            id: "dev.auralix.tema".into(),
            version: "1.0.0".parse().unwrap(),
            kind: "theme".into(),
            name: "Tema".into(),
            description: String::new(),
            archive: "https://registry.example/plugins/dev.auralix.tema-1.0.0.toml".into(),
            sha256: Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            size: bytes.len() as u64,
        }
    }

    fn store() -> (Store, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "titanyx-store-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        (Store::new(&root), root)
    }

    #[test]
    fn installs_lists_and_removes() {
        let (store, root) = store();
        let current: semver::Version = "0.1.0".parse().unwrap();
        let installed = store
            .install(&entry_for(THEME.as_bytes()), THEME.as_bytes(), &current)
            .unwrap();
        assert_eq!(installed.manifest.id, "dev.auralix.tema");
        assert_eq!(store.list().len(), 1);

        let index = RegistryIndex {
            schema: 1,
            generated_at: String::new(),
            plugins: vec![],
            revoked: vec!["dev.auralix.tema@1.0.0".into()],
        };
        assert_eq!(store.remove_revoked(&index), ["dev.auralix.tema"]);
        assert!(store.list().is_empty());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn refuses_tampered_or_mismatched_files() {
        let (store, root) = store();
        let current: semver::Version = "0.1.0".parse().unwrap();
        let entry = entry_for(THEME.as_bytes());

        let tampered = THEME.replace("#2FD3C5", "#FF0000");
        let mut same_size = entry.clone();
        same_size.size = tampered.len() as u64;
        assert!(matches!(
            store.install(&same_size, tampered.as_bytes(), &current),
            Err(StoreError::ChecksumMismatch)
        ));

        let other = THEME.replace("dev.auralix.tema", "dev.auralix.otro");
        assert!(matches!(
            store.install(&entry_for(other.as_bytes()), other.as_bytes(), &current),
            Err(StoreError::Mismatch { .. })
        ));

        let future = THEME.replace("min-titanyx = \"0.1\"", "min-titanyx = \"2.0\"");
        let mut entry = entry_for(future.as_bytes());
        entry.id = "dev.auralix.tema".into();
        assert!(matches!(
            store.install(&entry, future.as_bytes(), &current),
            Err(StoreError::Incompatible { .. })
        ));

        assert!(store.list().is_empty(), "nada se escribió");
        std::fs::remove_dir_all(root).ok();
    }
}
