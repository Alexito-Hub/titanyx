//! Plugins locales privados (opt-in del usuario).
//!
//! Viven en `data/local-plugins/<id>/`, completamente separados del registro
//! oficial firmado (`data/plugins/`). El registro remoto nunca puede instalar
//! ni ejecutar un plugin local: solo el usuario lo importa explícitamente
//! desde un paquete comprimido (`.titanyx-plugin`, `.auralix-plugin` o `.zip`)
//! o un manifiesto `local-plugin.toml`.

use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::is_valid_id;
use crate::store::MAX_MANIFEST_BYTES;

pub const LOCAL_MANIFEST_FILE: &str = "local-plugin.toml";
pub const LOCAL_ARCHIVE_EXT: &str = "titanyx-plugin";
pub const LEGACY_ARCHIVE_EXT: &str = "auralix-plugin";

/// Manifiesto `local-plugin.toml` de un plugin local ejecutable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LocalPluginManifest {
    pub id: String,
    pub name: String,
    pub version: semver::Version,
    #[serde(default)]
    pub description: String,
    /// Versiones de Titanyx compatibles (p. ej. `"0.1"`).
    /// Acepta también `min-auralix` por compatibilidad con paquetes e instalaciones anteriores.
    #[serde(alias = "min-auralix")]
    pub min_titanyx: semver::VersionReq,
    pub runner: LocalRunnerSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct LocalRunnerSpec {
    /// Programa a invocar (ruta absoluta, relativa al manifiesto o en PATH).
    pub command: String,
    /// Argumentos base antepuestos a los subcomandos (`discover`, `download`).
    #[serde(default)]
    pub args: Vec<String>,
    /// Directorio de trabajo del proceso.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workdir: Option<String>,
    /// Carpeta donde el plugin guarda descargas (se añade a la biblioteca al bajar).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<String>,
}

/// Recurso devuelto por `<plugin> discover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalResource {
    pub source_id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// Datos del formulario «+ Fuente» para registrar una fuente HTML/DOM en el plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSourceInput {
    pub id: String,
    pub url: String,
    pub search_url: String,
    pub system: Option<String>,
    pub language: Option<String>,
    pub item_selector: String,
    pub title_selector: String,
    pub link_selector: String,
    pub detail_selector: String,
    pub system_selector: String,
    pub language_selector: String,
}

impl Default for LocalSourceInput {
    fn default() -> Self {
        Self {
            id: String::new(),
            url: String::new(),
            search_url: String::new(),
            system: None,
            language: None,
            item_selector: "article".to_owned(),
            title_selector: "h2".to_owned(),
            link_selector: "a".to_owned(),
            detail_selector: String::new(),
            system_selector: String::new(),
            language_selector: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LocalDiscoverResponse {
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub items: Vec<LocalResource>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Eventos JSONL emitidos por `<plugin> download`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum LocalStreamEvent {
    Progress {
        downloaded: u64,
        #[serde(default)]
        total: Option<u64>,
        #[serde(default)]
        message: Option<String>,
    },
    Done {
        path: String,
    },
    Error {
        message: String,
    },
}

pub fn parse_discover_json(text: &str) -> Result<LocalDiscoverResponse, serde_json::Error> {
    serde_json::from_str(text)
}

pub fn parse_stream_event(line: &str) -> Result<LocalStreamEvent, serde_json::Error> {
    serde_json::from_str(line)
}

pub fn is_archive_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        e.eq_ignore_ascii_case(LOCAL_ARCHIVE_EXT)
            || e.eq_ignore_ascii_case(LEGACY_ARCHIVE_EXT)
            || e.eq_ignore_ascii_case("zip")
    })
}

#[derive(Debug, Clone)]
pub struct InstalledLocalPlugin {
    pub manifest: LocalPluginManifest,
    pub dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum LocalStoreError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("el manifiesto ocupa más de lo permitido")]
    TooLarge,
    #[error("no se pudo extraer el paquete del plugin: {0}")]
    Extract(String),
    #[error("local-plugin.toml no válido: {0}")]
    Invalid(String),
    #[error("necesita Titanyx {required}; esta versión es {current}")]
    Incompatible { required: String, current: String },
    #[error("identificador de plugin no válido")]
    BadId,
}

#[derive(Debug, Clone)]
pub struct LocalStore {
    root: PathBuf,
}

impl LocalStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn list(&self) -> Vec<InstalledLocalPlugin> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut plugins: Vec<InstalledLocalPlugin> = entries
            .flatten()
            .filter_map(|entry| {
                let dir = entry.path();
                let text = std::fs::read_to_string(dir.join(LOCAL_MANIFEST_FILE)).ok()?;
                let mut manifest: LocalPluginManifest = toml::from_str(&text).ok()?;
                validate_manifest(&manifest).ok()?;
                heal_relocated_runner_paths(&mut manifest, &dir);
                (entry.file_name().to_string_lossy() == manifest.id)
                    .then_some(InstalledLocalPlugin { manifest, dir })
            })
            .collect();
        plugins.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
        plugins
    }

    pub fn get(&self, id: &str) -> Option<InstalledLocalPlugin> {
        self.list().into_iter().find(|p| p.manifest.id == id)
    }

    /// Instala un plugin local desde:
    /// - un paquete comprimido `.titanyx-plugin`, `.auralix-plugin` o `.zip` (se extrae entero en
    ///   `data/local-plugins/<id>/` conservando `config.toml`, `downloads/`,
    ///   `state/`, `logs/` y `custom_sources/*.py` si ya estaba instalado), o
    /// - un fichero `local-plugin.toml` o carpeta local (modo desarrollo).
    pub fn install_from_path(
        &self,
        path: &Path,
        titanyx: &semver::Version,
    ) -> Result<InstalledLocalPlugin, LocalStoreError> {
        if path.is_file() && is_archive_path(path) {
            return self.install_from_archive(path, titanyx);
        }
        let manifest_path = if path.is_dir() {
            path.join(LOCAL_MANIFEST_FILE)
        } else {
            path.to_path_buf()
        };
        let mut manifest = read_and_validate_manifest(&manifest_path, titanyx)?;

        let base_dir = manifest_path
            .parent()
            .map(normalize_existing)
            .unwrap_or_else(|| PathBuf::from("."));
        resolve_runner_paths(&mut manifest, &base_dir);

        let serialized = toml::to_string_pretty(&manifest)
            .map_err(|e| LocalStoreError::Invalid(e.to_string()))?;
        let dir = self.root.join(&manifest.id);
        std::fs::create_dir_all(&dir)?;
        write_manifest_atomic(&dir, serialized.as_bytes())?;
        Ok(InstalledLocalPlugin { manifest, dir })
    }

    fn install_from_archive(
        &self,
        archive_path: &Path,
        titanyx: &semver::Version,
    ) -> Result<InstalledLocalPlugin, LocalStoreError> {
        std::fs::create_dir_all(&self.root)?;
        let root_norm = normalize_existing(&self.root);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let staging = root_norm.join(format!(".staging-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&staging)?;

        let outcome = (|| -> Result<InstalledLocalPlugin, LocalStoreError> {
            let file = std::fs::File::open(archive_path)?;
            let mut zip =
                zip::ZipArchive::new(file).map_err(|e| LocalStoreError::Extract(e.to_string()))?;
            // `extract` rechaza rutas con `..` o absolutas (protección zip-slip).
            zip.extract(&staging)
                .map_err(|e| LocalStoreError::Extract(e.to_string()))?;

            let content_root = find_extracted_root(&staging)?;
            let mut manifest =
                read_and_validate_manifest(&content_root.join(LOCAL_MANIFEST_FILE), titanyx)?;

            let target = root_norm.join(&manifest.id);
            resolve_runner_paths(&mut manifest, &target);

            // Al reinstalar o actualizar, conservar configuración, fuentes propias y descargas del usuario.
            if target.exists() {
                preserve_user_data(&target, &content_root)?;
            }

            let serialized = toml::to_string_pretty(&manifest)
                .map_err(|e| LocalStoreError::Invalid(e.to_string()))?;
            write_manifest_atomic(&content_root, serialized.as_bytes())?;

            let backup = root_norm.join(format!(".backup-{}-{stamp}", manifest.id));
            if target.exists() {
                std::fs::rename(&target, &backup)?;
            }
            if let Err(err) = std::fs::rename(&content_root, &target) {
                if backup.exists() {
                    let _ = std::fs::rename(&backup, &target);
                }
                return Err(err.into());
            }
            if backup.exists() {
                let _ = std::fs::remove_dir_all(&backup);
            }
            Ok(InstalledLocalPlugin {
                manifest,
                dir: target,
            })
        })();

        if staging.exists() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        outcome
    }

    pub fn remove(&self, id: &str) -> Result<(), LocalStoreError> {
        if !is_valid_id(id) {
            return Err(LocalStoreError::BadId);
        }
        let dir = self.root.join(id);
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
        Ok(())
    }
}

fn read_and_validate_manifest(
    manifest_path: &Path,
    titanyx: &semver::Version,
) -> Result<LocalPluginManifest, LocalStoreError> {
    let meta = std::fs::metadata(manifest_path)?;
    if meta.len() as usize > MAX_MANIFEST_BYTES {
        return Err(LocalStoreError::TooLarge);
    }
    let text = std::fs::read_to_string(manifest_path)?;
    let manifest: LocalPluginManifest =
        toml::from_str(&text).map_err(|e| LocalStoreError::Invalid(e.to_string()))?;
    validate_manifest(&manifest)?;
    if !manifest.min_titanyx.matches(titanyx) {
        return Err(LocalStoreError::Incompatible {
            required: manifest.min_titanyx.to_string(),
            current: titanyx.to_string(),
        });
    }
    Ok(manifest)
}

fn find_extracted_root(staging: &Path) -> Result<PathBuf, LocalStoreError> {
    if staging.join(LOCAL_MANIFEST_FILE).is_file() {
        return Ok(staging.to_path_buf());
    }
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(staging)?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if dirs.len() == 1 && dirs[0].join(LOCAL_MANIFEST_FILE).is_file() {
        return Ok(dirs.remove(0));
    }
    Err(LocalStoreError::Invalid(format!(
        "el paquete no contiene {LOCAL_MANIFEST_FILE} en su raíz"
    )))
}

fn preserve_user_data(existing_dir: &Path, new_dir: &Path) -> Result<(), LocalStoreError> {
    let old_cfg = existing_dir.join("config.toml");
    if old_cfg.is_file() {
        std::fs::copy(&old_cfg, new_dir.join("config.toml"))?;
    }
    for sub in ["downloads", "state", "logs"] {
        let src = existing_dir.join(sub);
        let dst = new_dir.join(sub);
        if src.is_dir() && !dst.exists() {
            std::fs::rename(&src, &dst)?;
        }
    }
    let old_custom = existing_dir.join("custom_sources");
    if old_custom.is_dir() {
        let new_custom = new_dir.join("custom_sources");
        std::fs::create_dir_all(&new_custom)?;
        for entry in std::fs::read_dir(&old_custom)?.flatten() {
            let src = entry.path();
            if src.is_file() && src.extension().and_then(|e| e.to_str()) == Some("py") {
                let dst = new_custom.join(entry.file_name());
                if !dst.exists() {
                    std::fs::copy(&src, &dst)?;
                }
            }
        }
    }
    Ok(())
}

fn write_manifest_atomic(dir: &Path, bytes: &[u8]) -> Result<(), LocalStoreError> {
    let temp = dir.join("local-plugin.toml.tmp");
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, dir.join(LOCAL_MANIFEST_FILE))?;
    Ok(())
}

fn resolve_runner_paths(manifest: &mut LocalPluginManifest, base_dir: &Path) {
    let workdir = match &manifest.runner.workdir {
        Some(raw) if !raw.trim().is_empty() => clean_join(base_dir, raw),
        _ => base_dir.to_path_buf(),
    };
    manifest.runner.workdir = Some(workdir.to_string_lossy().into_owned());

    if looks_like_relative_path(&manifest.runner.command) {
        let resolved_cmd = clean_join(&workdir, &manifest.runner.command);
        manifest.runner.command = resolved_cmd.to_string_lossy().into_owned();
    }

    if let Some(dl_dir) = &manifest.runner.download_dir
        && !dl_dir.trim().is_empty()
    {
        let resolved_dl = clean_join(&workdir, dl_dir);
        manifest.runner.download_dir = Some(resolved_dl.to_string_lossy().into_owned());
    }
}

/// Si la carpeta del plugin se movió o migró sin actualizar `local-plugin.toml`
/// (por ejemplo, al pasar de Auralix a Titanyx o al copiar la carpeta de datos),
/// reubica `workdir`, `command` y `download_dir` hacia la carpeta real `dir`.
fn heal_relocated_runner_paths(manifest: &mut LocalPluginManifest, dir: &Path) {
    let Some(raw_workdir) = manifest.runner.workdir.clone() else {
        return;
    };
    let old_workdir = Path::new(&raw_workdir);
    if old_workdir.exists() || !dir.is_dir() {
        return;
    }
    let dir_norm = normalize_existing(dir);
    let rebase = |raw: &str| -> Option<PathBuf> {
        let p = Path::new(raw);
        if let Ok(rel) = p.strip_prefix(old_workdir) {
            return Some(dir_norm.join(rel));
        }
        let norm_raw = raw.replace('/', "\\");
        let norm_old = raw_workdir.replace('/', "\\");
        let prefix = if norm_old.ends_with('\\') {
            norm_old
        } else {
            format!("{norm_old}\\")
        };
        if norm_raw.len() > prefix.len() && norm_raw[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            return Some(dir_norm.join(&norm_raw[prefix.len()..]));
        }
        None
    };

    if !Path::new(&manifest.runner.command).exists()
        && let Some(rebased_cmd) = rebase(&manifest.runner.command)
        && rebased_cmd.exists()
    {
        manifest.runner.command = rebased_cmd.to_string_lossy().into_owned();
    }
    manifest.runner.workdir = Some(dir_norm.to_string_lossy().into_owned());
    if let Some(dl) = manifest.runner.download_dir.as_deref()
        && let Some(rebased_dl) = rebase(dl)
    {
        manifest.runner.download_dir = Some(rebased_dl.to_string_lossy().into_owned());
    }
}

fn validate_manifest(manifest: &LocalPluginManifest) -> Result<(), LocalStoreError> {
    if !is_valid_id(&manifest.id) {
        return Err(LocalStoreError::BadId);
    }
    if manifest.name.trim().is_empty() {
        return Err(LocalStoreError::Invalid("falta el nombre".into()));
    }
    if manifest.runner.command.trim().is_empty() {
        return Err(LocalStoreError::Invalid("falta runner.command".into()));
    }
    Ok(())
}

fn looks_like_relative_path(cmd: &str) -> bool {
    let p = Path::new(cmd);
    !p.is_absolute() && (cmd.contains('/') || cmd.contains('\\') || cmd.starts_with('.'))
}

fn clean_join(base: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    };
    let mut cleaned = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                cleaned.pop();
            }
            other => cleaned.push(other.as_os_str()),
        }
    }
    cleaned
}

fn normalize_existing(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => resolved,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "titanyx-local-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_archive(dest: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(dest).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn installs_resolves_relative_paths_lists_and_removes() {
        let store_root = temp_dir("store");
        let plugin_src = temp_dir("src");
        let manifest_path = plugin_src.join(LOCAL_MANIFEST_FILE);
        std::fs::write(
            &manifest_path,
            r#"
id = "local.mi-gestor"
name = "Mi Gestor Privado"
version = "0.1.0"
description = "Descargas locales"
min-titanyx = "0.1"

[runner]
command = ".venv/Scripts/python.exe"
args = ["-m", "resource_plugin.cli", "--config", "config.toml"]
workdir = "."
download-dir = "downloads"
"#,
        )
        .unwrap();

        let store = LocalStore::new(&store_root);
        let current: semver::Version = "0.1.0".parse().unwrap();
        let installed = store.install_from_path(&plugin_src, &current).unwrap();
        assert_eq!(installed.manifest.id, "local.mi-gestor");
        assert!(Path::new(&installed.manifest.runner.command).is_absolute());
        assert!(Path::new(installed.manifest.runner.workdir.as_deref().unwrap()).is_absolute());
        assert!(
            Path::new(installed.manifest.runner.download_dir.as_deref().unwrap()).is_absolute()
        );

        assert_eq!(store.list().len(), 1);
        store.remove("local.mi-gestor").unwrap();
        assert!(store.list().is_empty());

        std::fs::remove_dir_all(&store_root).ok();
        std::fs::remove_dir_all(&plugin_src).ok();
    }

    #[test]
    fn installs_compressed_archive_and_preserves_user_config_on_upgrade() {
        let store_root = temp_dir("zip-store");
        let work = temp_dir("zip-work");
        let archive_v1 = work.join("mi-plugin-0.1.0.titanyx-plugin");
        let manifest_v1 = br#"
id = "local.paquete-zip"
name = "Paquete Comprimido"
version = "0.1.0"
min-titanyx = "0.1"

[runner]
command = "bin/plugin.exe"
args = ["--config", "config.toml"]
workdir = "."
download-dir = "downloads"
"#;
        build_archive(
            &archive_v1,
            &[
                ("local-plugin.toml", manifest_v1),
                ("bin/plugin.exe", b"fake-exe-v1"),
                ("config.toml", b"default-config"),
            ],
        );

        let store = LocalStore::new(&store_root);
        let current: semver::Version = "0.1.0".parse().unwrap();
        let installed = store.install_from_path(&archive_v1, &current).unwrap();
        assert_eq!(installed.manifest.version, "0.1.0".parse().unwrap());
        assert!(installed.dir.join("bin").join("plugin.exe").is_file());
        assert_eq!(
            PathBuf::from(&installed.manifest.runner.command),
            installed.dir.join("bin").join("plugin.exe")
        );

        // El usuario personaliza config.toml y tiene una descarga y un adaptador custom.
        std::fs::write(installed.dir.join("config.toml"), b"user-custom-config").unwrap();
        std::fs::create_dir_all(installed.dir.join("downloads")).unwrap();
        std::fs::write(installed.dir.join("downloads").join("rom.nes"), b"rom").unwrap();
        std::fs::create_dir_all(installed.dir.join("custom_sources")).unwrap();
        std::fs::write(
            installed.dir.join("custom_sources").join("mi_fuente.py"),
            b"# custom",
        )
        .unwrap();

        // Actualización a v0.2.0 dentro de una carpeta raíz en el ZIP.
        let archive_v2 = work.join("mi-plugin-0.2.0.zip");
        let manifest_v2 = std::str::from_utf8(manifest_v1)
            .unwrap()
            .replace("0.1.0", "0.2.0");
        build_archive(
            &archive_v2,
            &[
                ("paquete-v2/local-plugin.toml", manifest_v2.as_bytes()),
                ("paquete-v2/bin/plugin.exe", b"fake-exe-v2"),
                ("paquete-v2/config.toml", b"default-config-v2"),
            ],
        );

        let upgraded = store.install_from_path(&archive_v2, &current).unwrap();
        assert_eq!(upgraded.manifest.version, "0.2.0".parse().unwrap());
        assert_eq!(
            std::fs::read(upgraded.dir.join("bin").join("plugin.exe")).unwrap(),
            b"fake-exe-v2"
        );
        assert_eq!(
            std::fs::read(upgraded.dir.join("config.toml")).unwrap(),
            b"user-custom-config"
        );
        assert!(upgraded.dir.join("downloads").join("rom.nes").is_file());
        assert!(
            upgraded
                .dir
                .join("custom_sources")
                .join("mi_fuente.py")
                .is_file()
        );

        std::fs::remove_dir_all(&store_root).ok();
        std::fs::remove_dir_all(&work).ok();
    }

    #[test]
    fn parses_protocol_json_and_stream_events() {
        let disc = parse_discover_json(
            r#"{"sources":["s1"],"items":[{"source_id":"s1","title":"Demo","url":"https://a.local/d.nes","system":"nes"}],"warnings":[]}"#,
        )
        .unwrap();
        assert_eq!(disc.sources, ["s1"]);
        assert_eq!(disc.items.len(), 1);
        assert_eq!(disc.items[0].system.as_deref(), Some("nes"));

        let p =
            parse_stream_event(r#"{"event":"progress","downloaded":1024,"total":2048}"#).unwrap();
        assert_eq!(
            p,
            LocalStreamEvent::Progress {
                downloaded: 1024,
                total: Some(2048),
                message: None
            }
        );

        let d = parse_stream_event(r#"{"event":"done","path":"C:/roms/a.nes"}"#).unwrap();
        assert_eq!(
            d,
            LocalStreamEvent::Done {
                path: "C:/roms/a.nes".into()
            }
        );

        let e = parse_stream_event(r#"{"event":"error","message":"404"}"#).unwrap();
        assert_eq!(
            e,
            LocalStreamEvent::Error {
                message: "404".into()
            }
        );
    }

    #[test]
    fn supports_legacy_auralix_plugin_archives_and_relocated_manifests() {
        let store_root = temp_dir("legacy-store");
        let work = temp_dir("legacy-work");
        let legacy_archive = work.join("local.legacy-0.7.0.auralix-plugin");
        assert!(is_archive_path(&legacy_archive));

        let legacy_manifest = br#"
id = "local.legacy"
name = "Plugin Heredado"
version = "0.7.0"
min-auralix = "0.1"

[runner]
command = "bin/plugin.exe"
args = ["--config", "config.toml"]
workdir = "."
download-dir = "downloads"
"#;
        build_archive(
            &legacy_archive,
            &[
                ("local-plugin.toml", legacy_manifest),
                ("bin/plugin.exe", b"legacy-bin"),
                ("config.toml", b""),
            ],
        );

        let store = LocalStore::new(&store_root);
        let current: semver::Version = "0.1.0".parse().unwrap();
        let installed = store.install_from_path(&legacy_archive, &current).unwrap();
        assert_eq!(installed.manifest.id, "local.legacy");
        let saved = std::fs::read_to_string(installed.dir.join(LOCAL_MANIFEST_FILE)).unwrap();
        assert!(
            saved.contains("min-titanyx"),
            "al instalar normaliza el manifiesto: {saved}"
        );

        // También debe listar una instalación migrada cuyo local-plugin.toml aún use
        // `min-auralix` y rutas antiguas que ya no existen.
        let migrated_dir = store_root.join("local.migrated");
        std::fs::create_dir_all(migrated_dir.join("bin")).unwrap();
        std::fs::write(migrated_dir.join("bin").join("plugin.exe"), b"bin").unwrap();
        std::fs::write(
            migrated_dir.join(LOCAL_MANIFEST_FILE),
            r#"
id = "local.migrated"
name = "Plugin Migrado"
version = "0.7.0"
min-auralix = "^0.1"

[runner]
command = 'C:\NoExiste\Auralix\Auralix\data\local-plugins\local.migrated\bin\plugin.exe'
workdir = 'C:\NoExiste\Auralix\Auralix\data\local-plugins\local.migrated'
download-dir = 'C:\NoExiste\Auralix\Auralix\data\local-plugins\local.migrated\downloads'
"#,
        )
        .unwrap();

        let migrated = store
            .get("local.migrated")
            .expect("debe cargar plugin migrado con min-auralix");
        assert_eq!(
            PathBuf::from(&migrated.manifest.runner.command),
            normalize_existing(&migrated_dir)
                .join("bin")
                .join("plugin.exe")
        );
        assert_eq!(
            PathBuf::from(migrated.manifest.runner.workdir.as_deref().unwrap()),
            normalize_existing(&migrated_dir)
        );
        assert_eq!(
            PathBuf::from(migrated.manifest.runner.download_dir.as_deref().unwrap()),
            normalize_existing(&migrated_dir).join("downloads")
        );

        std::fs::remove_dir_all(&store_root).ok();
        std::fs::remove_dir_all(&work).ok();
    }
}
