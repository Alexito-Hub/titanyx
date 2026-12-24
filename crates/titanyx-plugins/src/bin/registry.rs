//! Herramienta del CI del registro de plugins.
//!
//! ```text
//! titanyx-registry validate <plugin.toml>...     valida manifiestos (código de salida ≠ 0 si falla)
//! titanyx-registry keygen <id-clave> <salida>    crea una clave de firma (guárdala como secreto del CI)
//! titanyx-registry sign <index.json> <clave>     escribe index.json.sig
//! titanyx-registry index <plugins> <salida> <url-base>
//!     valida cada <plugins>/<id>/plugin.toml, los copia a <salida>/plugins/<id>-<versión>.toml
//!     y genera <salida>/index.json (lee <plugins>/revoked.txt si existe)
//! ```

use std::path::Path;
use std::process::ExitCode;

use ed25519_dalek::SigningKey;
use titanyx_plugins::registry::sign_index;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("validate") if args.len() > 1 => validate(&args[1..]),
        Some("keygen") if args.len() == 3 => keygen(&args[1], Path::new(&args[2])),
        Some("sign") if args.len() == 3 => sign(Path::new(&args[1]), Path::new(&args[2])),
        Some("index") if args.len() == 4 => build_index(Path::new(&args[1]), Path::new(&args[2]), &args[3]),
        _ => Err(
            "uso: titanyx-registry validate <plugin.toml>... | keygen <id> <salida> | sign <index.json> <clave> | index <plugins> <salida> <url-base>"
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn validate(paths: &[String]) -> Result<(), String> {
    let mut failed = 0;
    for path in paths {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        match titanyx_plugins::parse_and_validate(&text) {
            Ok(manifest) => println!("ok    {path} ({} {})", manifest.id, manifest.version),
            Err(titanyx_plugins::ParseOutcome::Invalid(issues)) => {
                failed += 1;
                println!("ERROR {path}");
                for issue in issues {
                    println!("      - {issue}");
                }
            }
        }
    }
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("{failed} plugin(s) no válidos"))
    }
}

/// Fichero de clave: `<id>\n<64 hex de la clave privada>\n`.
fn keygen(key_id: &str, out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!(
            "{} ya existe: no se sobrescribe una clave",
            out.display()
        ));
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| format!("sin entropía del sistema: {e}"))?;
    let key = SigningKey::from_bytes(&secret);
    std::fs::write(out, format!("{key_id}\n{}\n", hex(&secret))).map_err(|e| e.to_string())?;
    println!(
        "clave privada en {} (guárdala como secreto del CI y bórrala del disco)",
        out.display()
    );
    println!("clave pública para OFFICIAL_KEYS:");
    println!(
        "TrustedKey {{ id: \"{key_id}\", public_key: {:?} }}",
        key.verifying_key().to_bytes()
    );
    Ok(())
}

fn sign(index: &Path, key_file: &Path) -> Result<(), String> {
    let key_text = std::fs::read_to_string(key_file).map_err(|e| e.to_string())?;
    let mut lines = key_text.lines();
    let (Some(key_id), Some(secret_hex)) = (lines.next(), lines.next()) else {
        return Err("fichero de clave mal formado".into());
    };
    let secret = unhex(secret_hex.trim()).ok_or("clave privada mal formada")?;
    let bytes = std::fs::read(index).map_err(|e| e.to_string())?;
    let signature = sign_index(&bytes, key_id.trim(), &SigningKey::from_bytes(&secret));
    let out = index.with_extension("json.sig");
    std::fs::write(
        &out,
        serde_json::to_vec_pretty(&signature).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    println!("firmado: {}", out.display());
    Ok(())
}

fn build_index(plugins: &Path, out: &Path, base_url: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use titanyx_plugins::registry::{IndexEntry, RegistryIndex, SCHEMA};

    let files = out.join("plugins");
    std::fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(plugins)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for dir in dirs.into_iter().filter(|d| d.join("plugin.toml").is_file()) {
        let path = dir.join("plugin.toml");
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes.clone())
            .map_err(|_| format!("{}: no es UTF-8", path.display()))?;
        let manifest = match titanyx_plugins::parse_and_validate(&text) {
            Ok(manifest) => manifest,
            Err(titanyx_plugins::ParseOutcome::Invalid(issues)) => {
                let list: Vec<String> = issues.iter().map(ToString::to_string).collect();
                return Err(format!("{}:\n  - {}", path.display(), list.join("\n  - ")));
            }
        };
        let kind = match manifest.kind() {
            Some(titanyx_plugins::PluginKind::Theme(_)) => "theme",
            Some(titanyx_plugins::PluginKind::HomebrewCatalog(_)) => "homebrew-catalog",
            Some(titanyx_plugins::PluginKind::MetadataSource(_)) => "metadata-source",
            None => unreachable!("validado"),
        };
        let file_name = format!("{}-{}.toml", manifest.id, manifest.version);
        std::fs::write(files.join(&file_name), &bytes).map_err(|e| e.to_string())?;
        entries.push(IndexEntry {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            kind: kind.into(),
            name: manifest.name.clone(),
            description: manifest.description.clone(),
            archive: format!("{}/plugins/{file_name}", base_url.trim_end_matches('/')),
            sha256: hex(&Sha256::digest(&bytes)),
            size: bytes.len() as u64,
        });
        println!("ok    {} {}", manifest.id, manifest.version);
    }
    let revoked = std::fs::read_to_string(plugins.join("revoked.txt"))
        .map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let index = RegistryIndex {
        schema: SCHEMA,
        generated_at: std::env::var("TITANYX_INDEX_DATE").unwrap_or_else(|_| "sin-fecha".into()),
        plugins: entries,
        revoked,
    };
    let json = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    std::fs::write(out.join("index.json"), json).map_err(|e| e.to_string())?;
    println!(
        "índice: {} plugins → {}",
        index.plugins.len(),
        out.join("index.json").display()
    );
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
