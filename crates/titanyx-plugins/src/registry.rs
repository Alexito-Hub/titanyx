//! Índice del registro oficial, firmado con ed25519.
//!
//! - `index.json`: lista de plugins (con el `sha256` de cada `.zip`) y retirados.
//! - `index.json.sig`: `{"key-id": "...", "signature": "<base64>"}` sobre los
//!   bytes exactos de `index.json`.
//!
//! El cliente trae incrustadas las claves públicas de confianza
//! ([`OFFICIAL_KEYS`]); un índice sin firma válida se descarta entero.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Versión del formato del índice que entiende este cliente.
pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy)]
pub struct TrustedKey {
    pub id: &'static str,
    pub public_key: [u8; 32],
}

/// Claves públicas del registro oficial (la privada vive solo fuera del repo
/// y en los secretos del CI). Para rotar: añadir la nueva, firmar con ella y
/// retirar la antigua en una versión posterior.
pub const OFFICIAL_KEYS: &[TrustedKey] = &[TrustedKey {
    id: "auralix-2026",
    public_key: [
        151, 5, 82, 111, 153, 67, 92, 165, 155, 210, 49, 174, 136, 29, 223, 78, 96, 151, 120, 104,
        214, 197, 102, 6, 244, 205, 84, 139, 4, 159, 35, 17,
    ],
}];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RegistryIndex {
    pub schema: u32,
    pub generated_at: String,
    pub plugins: Vec<IndexEntry>,
    /// `id@versión` retirados (copyright, seguridad…): el cliente los desactiva.
    #[serde(default)]
    pub revoked: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct IndexEntry {
    pub id: String,
    pub version: semver::Version,
    /// `theme` | `homebrew-catalog` | `metadata-source`.
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// URL del `plugin.toml` publicado (un plugin v1 es un único fichero de datos).
    pub archive: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SignatureFile {
    pub key_id: String,
    pub signature: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RegistryError {
    #[error("no hay claves de confianza configuradas")]
    NoTrustedKeys,
    #[error("firma ilegible: {0}")]
    MalformedSignature(String),
    #[error("la firma usa una clave desconocida: {0}")]
    UnknownKey(String),
    #[error("la firma del índice no es válida")]
    BadSignature,
    #[error("índice ilegible: {0}")]
    MalformedIndex(String),
    #[error("formato de índice {0} no soportado (este cliente entiende {SCHEMA})")]
    UnsupportedSchema(u32),
}

/// Verifica la firma y, solo si es válida, interpreta el índice.
pub fn verify_index(
    index_bytes: &[u8],
    signature_bytes: &[u8],
    trusted: &[TrustedKey],
) -> Result<RegistryIndex, RegistryError> {
    if trusted.is_empty() {
        return Err(RegistryError::NoTrustedKeys);
    }
    let file: SignatureFile = serde_json::from_slice(signature_bytes)
        .map_err(|e| RegistryError::MalformedSignature(e.to_string()))?;
    let key = trusted
        .iter()
        .find(|k| k.id == file.key_id)
        .ok_or_else(|| RegistryError::UnknownKey(file.key_id.clone()))?;
    let raw = BASE64
        .decode(&file.signature)
        .map_err(|e| RegistryError::MalformedSignature(e.to_string()))?;
    let raw: [u8; 64] = raw
        .try_into()
        .map_err(|_| RegistryError::MalformedSignature("longitud distinta de 64".into()))?;
    let verifying = VerifyingKey::from_bytes(&key.public_key)
        .map_err(|_| RegistryError::UnknownKey(file.key_id.clone()))?;
    verifying
        .verify_strict(index_bytes, &Signature::from_bytes(&raw))
        .map_err(|_| RegistryError::BadSignature)?;

    let index: RegistryIndex = serde_json::from_slice(index_bytes)
        .map_err(|e| RegistryError::MalformedIndex(e.to_string()))?;
    if index.schema != SCHEMA {
        return Err(RegistryError::UnsupportedSchema(index.schema));
    }
    Ok(index)
}

/// Firma `index.json` (lo usa el CI del registro).
pub fn sign_index(index_bytes: &[u8], key_id: &str, signing_key: &SigningKey) -> SignatureFile {
    SignatureFile {
        key_id: key_id.to_owned(),
        signature: BASE64.encode(signing_key.sign(index_bytes).to_bytes()),
    }
}

impl RegistryIndex {
    pub fn is_revoked(&self, id: &str, version: &semver::Version) -> bool {
        self.revoked
            .iter()
            .any(|r| r == id || *r == format!("{id}@{version}"))
    }

    /// Versión más reciente no retirada de cada plugin.
    pub fn available(&self) -> Vec<&IndexEntry> {
        let mut latest: std::collections::BTreeMap<&str, &IndexEntry> =
            std::collections::BTreeMap::new();
        for entry in self
            .plugins
            .iter()
            .filter(|e| !self.is_revoked(&e.id, &e.version))
        {
            let slot = latest.entry(&entry.id).or_insert(entry);
            if entry.version > slot.version {
                *slot = entry;
            }
        }
        latest.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn trusted() -> [TrustedKey; 1] {
        [TrustedKey {
            id: "auralix-2026",
            public_key: key().verifying_key().to_bytes(),
        }]
    }

    fn index_json() -> Vec<u8> {
        let entry = |id: &str, version: &str| IndexEntry {
            id: id.into(),
            version: version.parse().unwrap(),
            kind: "theme".into(),
            name: id.into(),
            description: String::new(),
            archive: format!("https://registry.example/plugins/{id}-{version}.zip"),
            sha256: "0".repeat(64),
            size: 100,
        };
        let index = RegistryIndex {
            schema: SCHEMA,
            generated_at: "2026-12-09T00:00:00Z".into(),
            plugins: vec![
                entry("org.a.tema", "1.0.0"),
                entry("org.a.tema", "1.1.0"),
                entry("org.b.cat", "2.0.0"),
            ],
            revoked: vec!["org.a.tema@1.1.0".into(), "org.b.cat".into()],
        };
        serde_json::to_vec_pretty(&index).unwrap()
    }

    #[test]
    fn accepts_a_correctly_signed_index() {
        let bytes = index_json();
        let signature = serde_json::to_vec(&sign_index(&bytes, "auralix-2026", &key())).unwrap();
        let index = verify_index(&bytes, &signature, &trusted()).unwrap();
        // 1.1.0 está retirada y org.b.cat entera también: solo queda 1.0.0.
        let available: Vec<_> = index
            .available()
            .iter()
            .map(|e| format!("{}@{}", e.id, e.version))
            .collect();
        assert_eq!(available, ["org.a.tema@1.0.0"]);
    }

    #[test]
    fn rejects_tampering_unknown_keys_and_missing_trust() {
        let bytes = index_json();
        let signature = serde_json::to_vec(&sign_index(&bytes, "auralix-2026", &key())).unwrap();

        let mut tampered = bytes.clone();
        let pos = tampered.iter().position(|&b| b == b'1').unwrap();
        tampered[pos] = b'9';
        assert_eq!(
            verify_index(&tampered, &signature, &trusted()),
            Err(RegistryError::BadSignature)
        );

        let other = serde_json::to_vec(&sign_index(&bytes, "otra-clave", &key())).unwrap();
        assert_eq!(
            verify_index(&bytes, &other, &trusted()),
            Err(RegistryError::UnknownKey("otra-clave".into()))
        );

        assert_eq!(
            verify_index(&bytes, &signature, &[]),
            Err(RegistryError::NoTrustedKeys)
        );
    }
}
