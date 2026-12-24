//! Reglas de validación. Las aplican el CI del registro (antes de publicar)
//! y el cliente (antes de instalar): un plugin manipulado tras la revisión
//! tampoco pasa.

use std::fmt;

use crate::manifest::{CatalogSpec, License, Manifest, PluginKind, ThemeSpec};

/// Tamaño máximo de un juego de catálogo.
pub const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

/// Licencias que permiten redistribuir (prefijos SPDX).
pub const ALLOWED_SPDX: &[&str] = &[
    "CC0-1.0",
    "CC-BY-",
    "CC-BY-SA-",
    "MIT",
    "Apache-2.0",
    "BSD-",
    "GPL-",
    "LGPL-",
    "MPL-2.0",
    "Zlib",
    "Unlicense",
];

/// Sistemas que admiten juegos de catálogo y sus extensiones de ROM.
/// PS3 y PS4 quedan fuera: requieren paquetes instalables, no ROMs.
const CATALOG_SYSTEMS: &[(&str, &[&str])] = &[
    ("arcade", &["zip"]),
    ("nes", &["nes", "fds", "unf"]),
    ("snes", &["sfc", "smc"]),
    ("gba", &["gba"]),
    ("ps1", &["chd", "pbp", "iso"]),
    ("ps2", &["chd", "iso"]),
    ("gamecube", &["rvz", "iso", "gcm"]),
    ("wii", &["rvz", "wbfs", "iso", "wad"]),
];

const THEME_SYSTEMS: &[&str] = &[
    "arcade", "nes", "snes", "gba", "ps1", "ps2", "gamecube", "wii", "ps3", "ps4",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    Syntax(String),
    BadId(String),
    EmptyName,
    KindCount,
    NoAllowedHosts,
    NoGames,
    NotHttps { game: String, url: String },
    HostNotAllowed { game: String, host: String },
    BadSha256 { game: String },
    TooLarge { game: String, size: u64 },
    UnknownSystem { game: String, system: String },
    WrongExtension { game: String, system: String },
    LicenseNotAllowed { game: String, license: String },
    PermissionNotHttps { game: String },
    HomepageNotHttps { game: String },
    BadColor { field: String, value: String },
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Syntax(e) => write!(f, "sintaxis: {e}"),
            Issue::BadId(id) => write!(f, "id «{id}» no válido: usa solo a-z, 0-9, '.' y '-'"),
            Issue::EmptyName => write!(f, "falta el nombre"),
            Issue::KindCount => write!(
                f,
                "debe haber exactamente una sección: theme, homebrew-catalog o metadata-source"
            ),
            Issue::NoAllowedHosts => write!(f, "el catálogo no declara allowed-hosts"),
            Issue::NoGames => write!(f, "el catálogo no tiene juegos"),
            Issue::NotHttps { game, url } => {
                write!(f, "«{game}»: la descarga debe ser HTTPS ({url})")
            }
            Issue::HostNotAllowed { game, host } => {
                write!(f, "«{game}»: el host {host} no está en allowed-hosts")
            }
            Issue::BadSha256 { game } => {
                write!(f, "«{game}»: sha256 debe tener 64 caracteres hexadecimales")
            }
            Issue::TooLarge { game, size } => {
                write!(f, "«{game}»: {size} bytes supera el máximo permitido")
            }
            Issue::UnknownSystem { game, system } => {
                write!(f, "«{game}»: sistema «{system}» no admitido en catálogos")
            }
            Issue::WrongExtension { game, system } => {
                write!(f, "«{game}»: la descarga no es una ROM de {system}")
            }
            Issue::LicenseNotAllowed { game, license } => {
                write!(
                    f,
                    "«{game}»: la licencia «{license}» no permite redistribuir (usa SPDX libre o author-permission)"
                )
            }
            Issue::PermissionNotHttps { game } => {
                write!(f, "«{game}»: author-permission debe ser una URL HTTPS")
            }
            Issue::HomepageNotHttps { game } => {
                write!(f, "«{game}»: homepage debe ser una URL HTTPS")
            }
            Issue::BadColor { field, value } => {
                write!(f, "tema: {field} = «{value}» no es un color #RRGGBB")
            }
        }
    }
}

/// Lista de incidencias; vacía = plugin válido.
pub fn validate(manifest: &Manifest) -> Vec<Issue> {
    let mut issues = Vec::new();
    if !is_valid_id(&manifest.id) {
        issues.push(Issue::BadId(manifest.id.clone()));
    }
    if manifest.name.trim().is_empty() {
        issues.push(Issue::EmptyName);
    }
    match manifest.kind() {
        None => issues.push(Issue::KindCount),
        Some(PluginKind::Theme(theme)) => validate_theme(theme, &mut issues),
        Some(PluginKind::HomebrewCatalog(catalog)) => validate_catalog(catalog, &mut issues),
        Some(PluginKind::MetadataSource(_)) => {} // El proveedor es un enum cerrado.
    }
    issues
}

fn validate_theme(theme: &ThemeSpec, issues: &mut Vec<Issue>) {
    let mut check = |field: &str, value: &str| {
        let ok = value.len() == 7
            && value.starts_with('#')
            && value[1..].chars().all(|c| c.is_ascii_hexdigit());
        if !ok {
            issues.push(Issue::BadColor {
                field: field.to_owned(),
                value: value.to_owned(),
            });
        }
    };
    for (field, value) in [
        ("accent", &theme.accent),
        ("background", &theme.background),
        ("surface", &theme.surface),
        ("text", &theme.text),
        ("muted", &theme.muted),
    ] {
        check(field, value);
    }
    for (system, [top, bottom]) in &theme.tiles {
        if !THEME_SYSTEMS.contains(&system.as_str()) {
            check(&format!("tiles.{system}"), "(sistema desconocido)");
            continue;
        }
        check(&format!("tiles.{system}[0]"), top);
        check(&format!("tiles.{system}[1]"), bottom);
    }
}

fn validate_catalog(catalog: &CatalogSpec, issues: &mut Vec<Issue>) {
    if catalog.allowed_hosts.is_empty() {
        issues.push(Issue::NoAllowedHosts);
    }
    if catalog.games.is_empty() {
        issues.push(Issue::NoGames);
    }
    for game in &catalog.games {
        let name = game.title.clone();
        match url::Url::parse(&game.download.url) {
            Ok(url) if url.scheme() == "https" => {
                let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
                if !catalog
                    .allowed_hosts
                    .iter()
                    .any(|h| h.eq_ignore_ascii_case(&host))
                {
                    issues.push(Issue::HostNotAllowed {
                        game: name.clone(),
                        host,
                    });
                }
                let path = url.path().to_ascii_lowercase();
                let extension = path
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_owned())
                    .unwrap_or_default();
                match CATALOG_SYSTEMS.iter().find(|(id, _)| *id == game.system) {
                    None => issues.push(Issue::UnknownSystem {
                        game: name.clone(),
                        system: game.system.clone(),
                    }),
                    Some((_, extensions)) if !extensions.contains(&extension.as_str()) => {
                        issues.push(Issue::WrongExtension {
                            game: name.clone(),
                            system: game.system.clone(),
                        });
                    }
                    Some(_) => {}
                }
            }
            _ => issues.push(Issue::NotHttps {
                game: name.clone(),
                url: game.download.url.clone(),
            }),
        }
        if !is_https(&game.homepage) {
            issues.push(Issue::HomepageNotHttps { game: name.clone() });
        }
        let sha = &game.download.sha256;
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            issues.push(Issue::BadSha256 { game: name.clone() });
        }
        if game.download.size == 0 || game.download.size > MAX_DOWNLOAD_BYTES {
            issues.push(Issue::TooLarge {
                game: name.clone(),
                size: game.download.size,
            });
        }
        match &game.license {
            License::Spdx(id)
                if !ALLOWED_SPDX.iter().any(|allowed| {
                    id == allowed || (allowed.ends_with('-') && id.starts_with(allowed))
                }) =>
            {
                issues.push(Issue::LicenseNotAllowed {
                    game: name.clone(),
                    license: id.clone(),
                });
            }
            License::AuthorPermission(url) if !is_https(url) => {
                issues.push(Issue::PermissionNotHttps { game: name.clone() })
            }
            _ => {}
        }
    }
}

/// `id` válido también como nombre de carpeta: empieza y acaba en
/// alfanumérico y no contiene `..` (sin rutas relativas ni ocultas).
pub fn is_valid_id(id: &str) -> bool {
    let edges_ok = id.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && id.chars().last().is_some_and(|c| c.is_ascii_alphanumeric());
    edges_ok
        && id.len() <= 64
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

fn is_https(text: &str) -> bool {
    url::Url::parse(text).is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_and_validate;

    const SHA: &str = "4b227777d4dd1fc61c6f884f48641d02b4d121d3fd328cb08b5531fcacdabf8a";

    fn catalog(game_fields: &str) -> String {
        format!(
            r#"
id = "org.ejemplo.homebrew-nes"
name = "Homebrew NES"
version = "1.0.0"
min-titanyx = "0.1"

[homebrew-catalog]
allowed-hosts = ["github.com"]

[[homebrew-catalog.games]]
title = "Aventura Libre"
system = "nes"
author = "Ejemplo"
homepage = "https://ejemplo.itch.io/aventura"
{game_fields}
"#
        )
    }

    fn issues_of(text: &str) -> Vec<Issue> {
        match parse_and_validate(text) {
            Ok(_) => Vec::new(),
            Err(crate::ParseOutcome::Invalid(issues)) => issues,
        }
    }

    #[test]
    fn accepts_a_free_homebrew_catalog() {
        let text = catalog(&format!(
            r#"license = {{ spdx = "CC-BY-4.0" }}
download = {{ url = "https://github.com/ejemplo/aventura/releases/download/v1/aventura.nes", sha256 = "{SHA}", size = 40976 }}"#
        ));
        assert_eq!(issues_of(&text), []);
    }

    #[test]
    fn rejects_what_a_piracy_catalog_would_need() {
        // Sin licencia libre, host no declarado, HTTP, ejecutable y sin hash válido.
        let text = catalog(
            r#"license = { spdx = "LicenseRef-Proprietary" }
download = { url = "http://roms-gratis.example/juego.exe", sha256 = "x", size = 1 }"#,
        );
        let issues = issues_of(&text);
        assert!(
            issues
                .iter()
                .any(|i| matches!(i, Issue::LicenseNotAllowed { .. })),
            "{issues:?}"
        );
        assert!(issues.iter().any(|i| matches!(i, Issue::NotHttps { .. })));
        assert!(issues.iter().any(|i| matches!(i, Issue::BadSha256 { .. })));

        let text = catalog(&format!(
            r#"license = {{ spdx = "MIT" }}
download = {{ url = "https://otro-host.example/juego.exe", sha256 = "{SHA}", size = 10 }}"#
        ));
        let issues = issues_of(&text);
        assert!(issues.contains(&Issue::HostNotAllowed {
            game: "Aventura Libre".into(),
            host: "otro-host.example".into()
        }));
        assert!(issues.contains(&Issue::WrongExtension {
            game: "Aventura Libre".into(),
            system: "nes".into()
        }));
    }

    #[test]
    fn author_permission_must_be_https() {
        let text = catalog(&format!(
            r#"license = {{ author-permission = "http://ejemplo.example/permiso" }}
download = {{ url = "https://github.com/e/a.nes", sha256 = "{SHA}", size = 10 }}"#
        ));
        assert!(issues_of(&text).contains(&Issue::PermissionNotHttps {
            game: "Aventura Libre".into()
        }));
    }

    #[test]
    fn exactly_one_kind_and_valid_theme_colors() {
        let theme = r##"
id = "org.ejemplo.tema"
name = "Tema"
version = "1.0.0"
min-titanyx = "0.1"
[theme]
accent = "#2FD3C5"
background = "#0E1016"
surface = "#1A1E29"
text = "#EEF1F6"
muted = "rojo"
[theme.tiles]
snes = ["#8B7CF6", "#4534B8"]
"##;
        assert_eq!(
            issues_of(theme),
            [Issue::BadColor {
                field: "muted".into(),
                value: "rojo".into()
            }]
        );

        let none = "id = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\nmin-titanyx = \"0.1\"\n";
        assert_eq!(issues_of(none), [Issue::KindCount]);
    }

    #[test]
    fn ids_cannot_escape_the_plugins_folder() {
        for bad in ["..", ".oculto", "a..b", "a/b", "Mayus", "fin.", ""] {
            assert!(!is_valid_id(bad), "{bad}");
        }
        assert!(is_valid_id("dev.auralix.tema-claro"));
    }

    #[test]
    fn accepts_legacy_min_auralix_manifest() {
        let legacy = r##"
id = "dev.auralix.tema-claro"
name = "Tema claro"
version = "1.0.0"
authors = ["Auralix"]
description = "Tema heredado"
min-auralix = "0.1"

[theme]
accent = "#0F9F94"
background = "#F2F4F8"
surface = "#FFFFFF"
text = "#151922"
muted = "#5B6475"
"##;
        assert_eq!(issues_of(legacy), []);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let text = "id = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\nmin-titanyx = \"0.1\"\nscript = \"rm -rf /\"\n";
        assert!(matches!(issues_of(text).as_slice(), [Issue::Syntax(_)]));
    }
}
