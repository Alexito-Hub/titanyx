use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `plugin.toml`. Exactamente una de las secciones `theme`,
/// `homebrew-catalog` o `metadata-source` debe estar presente.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: semver::Version,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub description: String,
    /// Versiones de Titanyx compatibles (requisito semver, p. ej. `"0.1"`).
    /// Acepta el nombre anterior `min-auralix` por compatibilidad con plugins ya publicados.
    #[serde(alias = "min-auralix")]
    pub min_titanyx: semver::VersionReq,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homebrew_catalog: Option<CatalogSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_source: Option<MetadataSpec>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PluginKind<'a> {
    Theme(&'a ThemeSpec),
    HomebrewCatalog(&'a CatalogSpec),
    MetadataSource(&'a MetadataSpec),
}

impl Manifest {
    /// `None` si no hay ninguna sección de tipo o hay más de una.
    pub fn kind(&self) -> Option<PluginKind<'_>> {
        match (&self.theme, &self.homebrew_catalog, &self.metadata_source) {
            (Some(theme), None, None) => Some(PluginKind::Theme(theme)),
            (None, Some(catalog), None) => Some(PluginKind::HomebrewCatalog(catalog)),
            (None, None, Some(source)) => Some(PluginKind::MetadataSource(source)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct ThemeSpec {
    pub accent: String,
    pub background: String,
    pub surface: String,
    pub text: String,
    pub muted: String,
    #[serde(default = "default_radius")]
    pub corner_radius: u8,
    /// Degradado de la tarjeta de cada sistema: `[arriba, abajo]`.
    #[serde(default)]
    pub tiles: BTreeMap<String, [String; 2]>,
}

fn default_radius() -> u8 {
    30
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CatalogSpec {
    /// Únicos hosts desde los que se permite descargar (HTTPS).
    pub allowed_hosts: Vec<String>,
    pub games: Vec<CatalogGame>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct CatalogGame {
    pub title: String,
    /// Identificador de sistema de Titanyx (`nes`, `snes`, `gba`…).
    pub system: String,
    pub author: String,
    /// Página del autor donde consta que el juego se puede descargar.
    pub homepage: String,
    pub license: License,
    pub download: Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum License {
    /// Identificador SPDX de la lista permitida (`CC0-1.0`, `MIT`…).
    Spdx(String),
    /// URL donde el autor concede permiso de redistribución.
    AuthorPermission(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Download {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct MetadataSpec {
    pub provider: MetadataProvider,
    #[serde(default)]
    pub media: Vec<String>,
}

/// Proveedores implementados dentro de Titanyx: el plugin solo los activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MetadataProvider {
    Screenscraper,
    Igdb,
    LibretroThumbnails,
}
