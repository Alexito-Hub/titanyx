//! Plugins de Titanyx: **solo datos, nunca código** (ver `docs/PLUGINS.md`).
//!
//! - [`Manifest`]: `plugin.toml` de un tema, catálogo homebrew o fuente de metadatos.
//! - [`validate`]: reglas que aplican igual el CI del registro y el cliente.
//! - [`registry`]: índice del registro firmado con ed25519 y lista de retirados.

pub mod local;
mod manifest;
pub mod registry;
pub mod store;
mod validate;

pub use manifest::{
    CatalogGame, CatalogSpec, Download, License, Manifest, MetadataProvider, MetadataSpec,
    PluginKind, ThemeSpec,
};
pub use validate::{ALLOWED_SPDX, Issue, MAX_DOWNLOAD_BYTES, is_valid_id, validate};

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("plugin.toml no válido: {0}")]
    Parse(#[from] toml::de::Error),
}

/// Lee y valida un `plugin.toml`. Devuelve el manifiesto solo si no hay incidencias.
pub fn parse_and_validate(text: &str) -> Result<Manifest, ParseOutcome> {
    let manifest: Manifest = toml::from_str(text)
        .map_err(|e| ParseOutcome::Invalid(vec![Issue::Syntax(e.to_string())]))?;
    let issues = validate(&manifest);
    if issues.is_empty() {
        Ok(manifest)
    } else {
        Err(ParseOutcome::Invalid(issues))
    }
}

#[derive(Debug)]
pub enum ParseOutcome {
    Invalid(Vec<Issue>),
}
