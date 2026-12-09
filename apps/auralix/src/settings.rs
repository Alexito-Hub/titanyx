//! Ajustes del usuario en `data/settings.toml`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Settings {
    /// `id` del plugin de tema activo; `None` = tema de serie.
    pub active_theme: Option<String>,
    #[serde(skip)]
    path: PathBuf,
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut settings: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        settings.path = path.to_path_buf();
        settings
    }

    pub fn save(&self) {
        let result = toml::to_string_pretty(self)
            .map_err(|e| e.to_string())
            .and_then(|text| std::fs::write(&self.path, text).map_err(|e| e.to_string()));
        if let Err(error) = result {
            tracing::warn!(%error, "no se pudieron guardar los ajustes");
        }
    }
}
