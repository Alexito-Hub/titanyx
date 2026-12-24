//! Detección del sistema de cada juego al escanear la biblioteca.
//!
//! Orden de confianza:
//! 1. **Estructura**: carpetas de PS3 (`PS3_GAME/USRDIR/EBOOT.BIN`) y de PS4
//!    instalado (`sce_sys/param.sfo` + `eboot.bin`); título leído de `PARAM.SFO`.
//! 2. **Extensión inequívoca**: `.sfc` → SNES, `.rvz` → Dolphin, etc.
//! 3. **Cabecera del disco** para formatos compartidos (`.iso`, `.bin`, `.cue`,
//!    `.chd`): `SYSTEM.CNF` con `BOOT2` (PS2) o `BOOT` (PS1), `PS3_DISC.SFB`
//!    (PS3), números mágicos de GameCube/Wii, pista CD/DVD en CHD.
//! 4. **Nombre de carpeta** (`.../PS2/...`, `.../Arcade/...`) si lo anterior no decide.
//!
//! Solo se leen unos pocos KB por fichero: nada se carga entero.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use titanyx_library::{Classifier, Detected};

use crate::System;

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDetector;

impl Classifier for SystemDetector {
    fn classify_dir(&self, dir: &Path) -> Option<Detected> {
        // PS3 disco: <juego>/PS3_GAME/USRDIR/EBOOT.BIN
        let eboot = dir.join("PS3_GAME").join("USRDIR").join("EBOOT.BIN");
        if eboot.is_file() {
            let sfo = dir.join("PS3_GAME").join("PARAM.SFO");
            let title = sfo_title(&sfo).unwrap_or_else(|| dir_name(dir));
            let serial = sfo_field(&sfo, "TITLE_ID");
            return Some(detected_with_serial(System::Ps3, title, serial, eboot));
        }
        // PS3 PSN / PKG instalado (`dev_hdd0/game/<TITLE_ID>/USRDIR/EBOOT.BIN`, nunca PS3_GAME solo).
        if !dir
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("PS3_GAME"))
        {
            let psn_eboot = dir.join("USRDIR").join("EBOOT.BIN");
            let psn_sfo = dir.join("PARAM.SFO");
            if psn_eboot.is_file() && psn_sfo.is_file() {
                let title = sfo_title(&psn_sfo).unwrap_or_else(|| dir_name(dir));
                let serial = sfo_field(&psn_sfo, "TITLE_ID").or_else(|| Some(dir_name(dir)));
                return Some(detected_with_serial(System::Ps3, title, serial, psn_eboot));
            }
        }
        // PS4 instalado: <juego>/eboot.bin + <juego>/sce_sys/param.sfo
        let sfo = dir.join("sce_sys").join("param.sfo");
        let eboot = dir.join("eboot.bin");
        if sfo.is_file() && eboot.is_file() {
            let title = sfo_title(&sfo).unwrap_or_else(|| dir_name(dir));
            let serial = sfo_field(&sfo, "TITLE_ID").or_else(|| Some(dir_name(dir)));
            return Some(detected_with_serial(System::Ps4, title, serial, eboot));
        }
        None
    }

    fn classify_file(&self, file: &Path) -> Option<Detected> {
        let ext = file.extension()?.to_str()?.to_ascii_lowercase();
        let title = file.file_stem()?.to_string_lossy().into_owned();
        if ext == "iso" || ext == "img" {
            if let Some((sys, iso_title, iso_serial)) = inspect_disc_metadata(file) {
                let final_title =
                    iso_title.unwrap_or_else(|| clean_display_title(&title, sys.id()));
                return Some(detected_with_serial(
                    sys,
                    final_title,
                    iso_serial,
                    file.to_path_buf(),
                ));
            }
            let sys = hint(file, DISC_SYSTEMS)?;
            return Some(detected(
                sys,
                clean_display_title(&title, sys.id()),
                file.to_path_buf(),
            ));
        }
        let system = match ext.as_str() {
            "nes" | "fds" | "unf" | "unif" => System::Nes,
            "sfc" | "smc" | "fig" | "swc" => System::Snes,
            "gba" => System::GameBoyAdvance,
            "gcm" => System::GameCube,
            "wbfs" | "wad" => System::Wii,
            "pbp" => System::Ps1,
            "rvz" | "wia" => {
                wia_system(file).or_else(|| hint(file, &[System::GameCube, System::Wii]))?
            }
            "gcz" | "ciso" => hint(file, &[System::Wii]).unwrap_or(System::GameCube),
            "zip" | "7z" => {
                // Los paquetes de BIOS de Arcade (p. ej. neogeo.zip) no son juegos lanzables.
                if is_arcade_bios_stem(&title) {
                    return None;
                }
                hint(file, &[System::Arcade]).unwrap_or(System::Arcade)
            }
            "chd" => chd_system(file).or_else(|| hint(file, &[System::Ps1, System::Ps2]))?,
            "cue" => return classify_cue(file, title),
            // Un .bin suelto sin .cue: solo si es una imagen de disco reconocible.
            "bin" => disc_system(file).or_else(|| hint(file, &[System::Ps1, System::Ps2]))?,
            _ => return None,
        };
        let serial = match system {
            System::Ps1 => ps1_disc_serial(file),
            System::Ps2 => ps2_disc_serial(file),
            _ => None,
        };
        Some(detected_with_serial(
            system,
            clean_display_title(&title, system.id()),
            serial,
            file.to_path_buf(),
        ))
    }
}

const DISC_SYSTEMS: &[System] = &[
    System::Ps1,
    System::Ps2,
    System::GameCube,
    System::Wii,
    System::Ps3,
];

pub const ARCADE_BIOS_STEMS: &[&str] = &[
    "neogeo",
    "qsound",
    "qsound_hle",
    "pgm",
    "skns",
    "ym2608",
    "ym2413",
    "decocass",
    "isgsm",
    "namcoc69",
    "namcoc70",
    "namcoc75",
    "naomi",
    "naomi2",
    "awbios",
    "stvbios",
    "sys573",
    "zn1",
    "zn2",
    "tps",
    "konamigx",
    "taitogn",
    "cpzn1",
    "cpzn2",
    "acpsx",
    "hng64",
    "midssio",
    "chihiro",
    "triforce",
    "galgbios",
    "bubsys",
    "sammymdl",
    "hikaru",
    "segasp",
    "lindbios",
    "macsbios",
    "playch10",
    "nss",
    "megaplay",
    "megatech",
    "kviper",
    "coh1000a",
    "coh1000c",
    "coh1000w",
    "coh1001l",
    "coh1002e",
    "coh1002m",
    "coh3002c",
    "coh3002t",
];

pub fn is_arcade_bios_stem(stem: &str) -> bool {
    let lower = stem.trim().to_ascii_lowercase();
    ARCADE_BIOS_STEMS.contains(&lower.as_str())
}

fn detected(system: System, title: String, launch_path: PathBuf) -> Detected {
    Detected {
        system: system.id().to_owned(),
        title,
        serial: None,
        launch_path,
        consumes: Vec::new(),
    }
}

fn detected_with_serial(
    system: System,
    title: String,
    serial: Option<String>,
    launch_path: PathBuf,
) -> Detected {
    Detected {
        system: system.id().to_owned(),
        title,
        serial,
        launch_path,
        consumes: Vec::new(),
    }
}

fn dir_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `.cue`: el juego es el `.cue`; sus `.bin` quedan consumidos.
fn classify_cue(cue: &Path, title: String) -> Option<Detected> {
    let text = std::fs::read_to_string(cue).ok()?;
    let dir = cue.parent()?;
    let tracks: Vec<PathBuf> = text
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("FILE")?.trim();
            let name = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            Some(dir.join(name))
        })
        .collect();
    let first = tracks.first()?;
    let system = disc_system(first).or_else(|| hint(cue, &[System::Ps1, System::Ps2]))?;
    let serial = match system {
        System::Ps1 => ps1_disc_serial(cue),
        System::Ps2 => ps2_disc_serial(first),
        _ => None,
    };
    Some(Detected {
        system: system.id().to_owned(),
        title: clean_display_title(&title, system.id()),
        serial,
        launch_path: cue.to_path_buf(),
        consumes: tracks,
    })
}

/// Convierte un nombre de archivo o romset en un título real limpio para la interfaz:
/// quita etiquetas `(...)` / `[...]` como `(Europe) (En,Fr,De,Es,It,Nl) (EDC)` y traduce
/// romsets cortos de Arcade (`mslug`, `kof2002`, `sfiii3`) a sus nombres reales.
pub fn clean_display_title(raw: &str, system: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if system.eq_ignore_ascii_case("arcade") {
        let lower = trimmed.to_ascii_lowercase();
        if let Some(real) = arcade_real_title(&lower) {
            return real.to_owned();
        }
    }

    let mut out = String::with_capacity(trimmed.len());
    let mut round = 0usize;
    let mut square = 0usize;
    for ch in trimmed.chars() {
        match ch {
            '(' => round += 1,
            ')' => round = round.saturating_sub(1),
            '[' => square += 1,
            ']' => square = square.saturating_sub(1),
            _ if round == 0 && square == 0 => out.push(ch),
            _ => {}
        }
    }
    let cleaned = out
        .replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = cleaned
        .trim_matches(|c: char| matches!(c, '-' | '–' | '·' | ' '))
        .trim();
    if cleaned.is_empty() {
        trimmed.to_owned()
    } else if system.eq_ignore_ascii_case("arcade") {
        arcade_real_title(&cleaned.to_ascii_lowercase())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| cleaned.to_owned())
    } else {
        cleaned.to_owned()
    }
}

fn arcade_real_title(slug: &str) -> Option<&'static str> {
    let name = match slug {
        "mslug" => "Metal Slug",
        "mslug2" => "Metal Slug 2",
        "mslugx" => "Metal Slug X",
        "mslug3" | "mslug3n" | "mslug3h" => "Metal Slug 3",
        "mslug4" | "mslug4h" => "Metal Slug 4",
        "mslug5" | "mslug5h" => "Metal Slug 5",
        "dino" | "dinou" | "dinoj" => "Cadillacs and Dinosaurs",
        "sf2" => "Street Fighter II: The World Warrior",
        "sf2ce" => "Street Fighter II: Champion Edition",
        "sf2hf" => "Street Fighter II': Hyper Fighting",
        "ssf2" => "Super Street Fighter II",
        "ssf2t" => "Super Street Fighter II Turbo",
        "hsf2" => "Hyper Street Fighter II",
        "sfa" => "Street Fighter Alpha",
        "sfa2" => "Street Fighter Alpha 2",
        "sfa3" => "Street Fighter Alpha 3",
        "sfiii" => "Street Fighter III: New Generation",
        "sfiii2" => "Street Fighter III: 2nd Impact",
        "sfiii3" | "sfiii3n" | "sfiii3nr1" => "Street Fighter III: 3rd Strike",
        "kof94" => "The King of Fighters '94",
        "kof95" => "The King of Fighters '95",
        "kof96" => "The King of Fighters '96",
        "kof97" => "The King of Fighters '97",
        "kof98" => "The King of Fighters '98",
        "kof99" => "The King of Fighters '99",
        "kof2000" => "The King of Fighters 2000",
        "kof2001" => "The King of Fighters 2001",
        "kof2002" | "kf2k2mp2" => "The King of Fighters 2002",
        "kof2003" => "The King of Fighters 2003",
        "mvsc" => "Marvel vs. Capcom",
        "xmvsf" => "X-Men vs. Street Fighter",
        "mshvsf" => "Marvel Super Heroes vs. Street Fighter",
        "msh" => "Marvel Super Heroes",
        "xmcota" => "X-Men: Children of the Atom",
        "ffight" => "Final Fight",
        "captcomm" => "Captain Commando",
        "punisher" => "The Punisher",
        "avsp" => "Alien vs. Predator",
        "ddsom" => "Dungeons & Dragons: Shadow over Mystara",
        "ddtod" => "Dungeons & Dragons: Tower of Doom",
        "knights" => "Knights of the Round",
        "kod" => "The King of Dragons",
        "wof" => "Warriors of Fate",
        "garou" => "Garou: Mark of the Wolves",
        "fatfury1" => "Fatal Fury",
        "fatfury2" => "Fatal Fury 2",
        "fatfursp" => "Fatal Fury Special",
        "rbff2" => "Real Bout Fatal Fury 2",
        "samsho" => "Samurai Shodown",
        "samsho2" => "Samurai Shodown II",
        "samsho3" => "Samurai Shodown III",
        "samsho4" => "Samurai Shodown IV",
        "samsho5" | "samsh5sp" => "Samurai Shodown V",
        "lastblad" => "The Last Blade",
        "lastbld2" => "The Last Blade 2",
        "pacman" => "Pac-Man",
        "mspacman" => "Ms. Pac-Man",
        "dkong" => "Donkey Kong",
        "galaga" => "Galaga",
        "digdug" => "Dig Dug",
        "simpsons" => "The Simpsons",
        "tmnt" => "Teenage Mutant Ninja Turtles",
        "tmnt2" => "TMNT: Turtles in Time",
        "ssriders" => "Sunset Riders",
        "contra" => "Contra",
        "snowbros" => "Snow Bros.",
        "bublbobl" => "Bubble Bobble",
        "ddragon" => "Double Dragon",
        "gng" => "Ghosts 'n Goblins",
        "ghouls" => "Ghouls 'n Ghosts",
        "outrun" => "Out Run",
        "goldnaxe" => "Golden Axe",
        "shinobi" => "Shinobi",
        "strider" => "Strider",
        "pang" => "Pang",
        "pbobblen" => "Puzzle Bobble",
        "wjammers" => "Windjammers",
        "shocktro" => "Shock Troopers",
        "blazstar" => "Blazing Star",
        "pulstar" => "Pulstar",
        "1942" => "1942",
        "1943" => "1943: The Battle of Midway",
        "1944" => "1944: The Loop Master",
        "rtype" => "R-Type",
        "raiden" => "Raiden",
        "ddonpach" => "DoDonPachi",
        "sengoku3" => "Sengoku 3",
        "toki" => "Toki",
        "jojoba" => "JoJo's Bizarre Adventure",
        "vsav" => "Vampire Savior",
        "s1945" | "s1945p" => "Strikers 1945",
        "sonicwi2" => "Aero Fighters 2",
        "mk" => "Mortal Kombat",
        "mk2" => "Mortal Kombat II",
        "umk3" => "Ultimate Mortal Kombat 3",
        "nbajam" => "NBA Jam",
        _ => return None,
    };
    Some(name)
}

// --- Pistas por nombre de carpeta ---------------------------------------------

/// Busca, desde la carpeta del fichero hacia la raíz, un nombre que
/// indique el sistema, limitado a `allowed`.
fn hint(file: &Path, allowed: &[System]) -> Option<System> {
    file.ancestors().skip(1).find_map(|dir| {
        let name = dir.file_name()?.to_string_lossy().to_ascii_lowercase();
        let compact: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let tokens: Vec<&str> = name
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let has = |words: &[&str]| words.iter().any(|w| tokens.contains(w) || compact == *w);
        let system = if has(&["ps2", "playstation2"]) {
            System::Ps2
        } else if has(&["ps3", "playstation3"]) {
            System::Ps3
        } else if has(&["ps4", "playstation4"]) {
            System::Ps4
        } else if has(&["ps1", "psx", "psone", "playstation1", "playstation"]) {
            System::Ps1
        } else if has(&["gamecube", "gc", "ngc"]) {
            System::GameCube
        } else if has(&["wii"]) {
            System::Wii
        } else if has(&["arcade", "fbneo", "fba", "mame", "neogeo"]) {
            System::Arcade
        } else if has(&["snes", "superfamicom", "supernintendo", "sfc"]) {
            System::Snes
        } else if has(&["nes", "famicom", "fc"]) {
            System::Nes
        } else if has(&["gba", "gameboyadvance"]) {
            System::GameBoyAdvance
        } else {
            return None;
        };
        allowed.contains(&system).then_some(system)
    })
}

// --- Cabeceras de disco --------------------------------------------------------

const GAMECUBE_MAGIC: u32 = 0xC233_9F3D; // offset 0x1C
const WII_MAGIC: u32 = 0x5D1C_9EA3; // offset 0x18

/// Extrae el serial oficial de un disco PS1 (p. ej. `SCES-02105`) leyendo `SYSTEM.CNF`
/// o el directorio raíz ISO9660 desde un `.cue`, `.bin` o `.iso`.
pub fn ps1_disc_serial(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let image = if ext == "cue" {
        let text = std::fs::read_to_string(path).ok()?;
        let dir = path.parent()?;
        text.lines().find_map(|line| {
            let rest = line.trim().strip_prefix("FILE")?.trim();
            let name = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            Some(dir.join(name))
        })?
    } else {
        path.to_path_buf()
    };

    let mut file = File::open(&image).ok()?;
    let mut head = [0u8; 0x20];
    file.read_exact(&mut head).ok()?;
    let mut disc = Iso9660::open(file, &head)?;
    let files = disc.root_files()?;
    if let Some(cnf) = files
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case("SYSTEM.CNF;1"))
    {
        if let Some(raw) = disc.read_file(cnf.lba, cnf.size.min(4096)) {
            let text = String::from_utf8_lossy(&raw);
            for line in text.lines() {
                let upper = line.trim().to_ascii_uppercase();
                if upper.starts_with("BOOT2") {
                    return None;
                }
                if upper.starts_with("BOOT")
                    && let Some((_, rhs)) = line.split_once('=')
                    && let Some(serial) = normalize_ps1_serial(rhs)
                {
                    return Some(serial);
                }
            }
        }
    }
    files.iter().find_map(|f| normalize_ps1_serial(&f.name))
}

fn normalize_ps1_serial(raw: &str) -> Option<String> {
    let trimmed = raw.trim().split(';').next()?.trim();
    let tail = trimmed.rsplit(['\\', '/', ':']).next()?.trim();
    let mut letters = String::with_capacity(4);
    let mut digits = String::with_capacity(5);
    for ch in tail.chars() {
        if letters.len() < 4 && ch.is_ascii_alphabetic() {
            letters.push(ch.to_ascii_uppercase());
        } else if letters.len() == 4 && digits.len() < 5 && ch.is_ascii_digit() {
            digits.push(ch);
        }
    }
    if letters.len() == 4 && digits.len() == 5 {
        Some(format!("{letters}-{digits}"))
    } else {
        None
    }
}

/// Extrae el serial oficial de un disco PS2 (p. ej. `SLUS-20946` o `SLES-54841`) desde `SYSTEM.CNF`
/// o, como respaldo para imágenes comprimidas (`.chd`), desde el nombre del archivo.
pub fn ps2_disc_serial(path: &Path) -> Option<String> {
    if let Ok(mut file) = File::open(path) {
        let mut head = [0u8; 0x20];
        if file.read_exact(&mut head).is_ok()
            && let Some(mut disc) = Iso9660::open(file, &head)
            && let Some(files) = disc.root_files()
            && let Some(cnf) = files
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case("SYSTEM.CNF;1"))
            && let Some(raw) = disc.read_file(cnf.lba, cnf.size.min(4096))
        {
            let text = String::from_utf8_lossy(&raw);
            for line in text.lines() {
                if let Some((key, val)) = line.split_once('=')
                    && key.trim().eq_ignore_ascii_case("BOOT2")
                    && let Some(serial) = normalize_ps1_serial(val)
                {
                    return Some(serial);
                }
            }
        }
    }
    // Respaldo: buscar patrón `XXXX_123.45` o `XXXX-12345` en el nombre de archivo.
    let name = path.file_name()?.to_string_lossy();
    for token in name.split(|c: char| matches!(c, ' ' | '(' | ')' | '[' | ']')) {
        if let Some(serial) = normalize_ps1_serial(token) {
            return Some(serial);
        }
    }
    None
}

/// ISO 2048, BIN raw 2352 (modo 1 o 2), o imagen GameCube/Wii.
fn disc_system(path: &Path) -> Option<System> {
    inspect_disc_metadata(path).map(|(sys, _, _)| sys)
}

/// Lee `(sistema, título_opcional, serial_opcional)` de una imagen de disco sin extraerla.
fn inspect_disc_metadata(path: &Path) -> Option<(System, Option<String>, Option<String>)> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 0x20];
    file.read_exact(&mut head).ok()?;
    if u32::from_be_bytes(head[0x18..0x1C].try_into().ok()?) == WII_MAGIC {
        return Some((System::Wii, None, None));
    }
    if u32::from_be_bytes(head[0x1C..0x20].try_into().ok()?) == GAMECUBE_MAGIC {
        return Some((System::GameCube, None, None));
    }

    let mut disc = Iso9660::open(file, &head)?;
    let files = disc.root_files()?;
    let find = |name: &str| {
        files.iter().find(|f| {
            f.name.eq_ignore_ascii_case(name) || f.name.eq_ignore_ascii_case(&format!("{name};1"))
        })
    };
    if find("PS3_DISC.SFB").is_some() {
        let mut ps3_title = None;
        let mut ps3_serial = None;
        if let Some(dir) = find("PS3_GAME")
            && let Some(sub) = disc.dir_files(dir.lba, dir.size)
            && let Some(sfo) = sub.iter().find(|f| {
                f.name.eq_ignore_ascii_case("PARAM.SFO")
                    || f.name.eq_ignore_ascii_case("PARAM.SFO;1")
            })
            && let Some(raw) = disc.read_file(sfo.lba, sfo.size.min(64 * 1024))
        {
            ps3_title = parse_sfo_field(&raw, "TITLE");
            ps3_serial = parse_sfo_field(&raw, "TITLE_ID");
        }
        return Some((System::Ps3, ps3_title, ps3_serial));
    }
    let cnf = find("SYSTEM.CNF")?;
    let text = disc.read_file(cnf.lba, cnf.size.min(4096))?;
    let text_str = String::from_utf8_lossy(&text);
    let upper = text_str.to_ascii_uppercase();
    if upper.contains("BOOT2") {
        let serial = text_str.lines().find_map(|l| {
            l.split_once('=')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("BOOT2"))
                .and_then(|(_, v)| normalize_ps1_serial(v))
        });
        Some((System::Ps2, None, serial))
    } else if upper.contains("BOOT") {
        let serial = text_str.lines().find_map(|l| {
            l.split_once('=')
                .filter(|(k, _)| k.trim().eq_ignore_ascii_case("BOOT"))
                .and_then(|(_, v)| normalize_ps1_serial(v))
        });
        Some((System::Ps1, None, serial))
    } else {
        None
    }
}

struct RootFile {
    name: String,
    lba: u32,
    size: u32,
}

struct Iso9660 {
    file: File,
    sector_size: u64,
    data_offset: u64,
}

impl Iso9660 {
    const SYNC: [u8; 12] = [
        0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00,
    ];

    fn open(file: File, head: &[u8; 0x20]) -> Option<Self> {
        let (sector_size, data_offset) = if head[..12] == Self::SYNC {
            // Sector raw de CD: 12 sync + 4 cabecera (+ 8 subcabecera en modo 2).
            (2352, if head[15] == 2 { 24 } else { 16 })
        } else {
            (2048, 0)
        };
        let mut disc = Self {
            file,
            sector_size,
            data_offset,
        };
        let pvd = disc.sector(16)?;
        (pvd[0] == 1 && &pvd[1..6] == b"CD001").then_some(disc)
    }

    fn sector(&mut self, lba: u32) -> Option<[u8; 2048]> {
        let mut buffer = [0u8; 2048];
        self.file
            .seek(SeekFrom::Start(
                u64::from(lba) * self.sector_size + self.data_offset,
            ))
            .ok()?;
        self.file.read_exact(&mut buffer).ok()?;
        Some(buffer)
    }

    fn root_files(&mut self) -> Option<Vec<RootFile>> {
        let pvd = self.sector(16)?;
        let root = &pvd[156..156 + 34];
        let lba = u32::from_le_bytes(root[2..6].try_into().ok()?);
        let size = u32::from_le_bytes(root[10..14].try_into().ok()?);
        self.dir_files(lba, size)
    }

    fn dir_files(&mut self, lba: u32, size: u32) -> Option<Vec<RootFile>> {
        let sectors = size.div_ceil(2048).clamp(1, 16);
        let mut files = Vec::new();
        for i in 0..sectors {
            let data = self.sector(lba + i)?;
            let mut offset = 0usize;
            while offset < data.len() {
                let len = data[offset] as usize;
                if len == 0 || offset + len > data.len() {
                    break;
                }
                let record = &data[offset..offset + len];
                let name_len = record.get(32).copied().unwrap_or(0) as usize;
                if let Some(name) = record.get(33..33 + name_len) {
                    files.push(RootFile {
                        name: String::from_utf8_lossy(name).into_owned(),
                        lba: u32::from_le_bytes(record[2..6].try_into().ok()?),
                        size: u32::from_le_bytes(record[10..14].try_into().ok()?),
                    });
                }
                offset += len;
            }
        }
        Some(files)
    }

    fn read_file(&mut self, lba: u32, size: u32) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(size as usize);
        for i in 0..size.div_ceil(2048) {
            out.extend_from_slice(&self.sector(lba + i)?);
        }
        out.truncate(size as usize);
        Some(out)
    }
}

/// WIA/RVZ (Dolphin): `wia_disc_t.disc_type` (u32 BE en 0x48): 1 = GameCube, 2 = Wii.
fn wia_system(path: &Path) -> Option<System> {
    let mut head = [0u8; 0x4C];
    File::open(path).ok()?.read_exact(&mut head).ok()?;
    if &head[..3] != b"RVZ" && &head[..3] != b"WIA" {
        return None;
    }
    match u32::from_be_bytes(head[0x48..0x4C].try_into().ok()?) {
        1 => Some(System::GameCube),
        2 => Some(System::Wii),
        _ => None,
    }
}

/// CHD v5: la primera entrada de metadatos dice si es CD (PS1) o DVD (PS2).
fn chd_system(path: &Path) -> Option<System> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; 56];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != b"MComprHD" || u32::from_be_bytes(header[12..16].try_into().ok()?) != 5 {
        return None;
    }
    let meta_offset = u64::from_be_bytes(header[48..56].try_into().ok()?);
    file.seek(SeekFrom::Start(meta_offset)).ok()?;
    let mut tag = [0u8; 4];
    file.read_exact(&mut tag).ok()?;
    match &tag {
        b"DVD " => Some(System::Ps2),
        b"CHT2" | b"CHTR" | b"CHCD" | b"CHGD" => Some(System::Ps1),
        _ => None,
    }
}

// --- PARAM.SFO (PS3/PS4) ---------------------------------------------------------

/// Lee la clave `TITLE` de un `PARAM.SFO`.
pub fn sfo_title(path: &Path) -> Option<String> {
    sfo_field(path, "TITLE")
}

/// Lee cualquier campo UTF-8 de un `PARAM.SFO` (`TITLE`, `TITLE_ID`, `CATEGORY`, `APP_VER`…).
pub fn sfo_field(path: &Path, target_key: &str) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    parse_sfo_field(&data, target_key)
}

pub fn parse_sfo_field(data: &[u8], target_key: &str) -> Option<String> {
    let u32_at = |at: usize| {
        data.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()))
    };
    let u16_at = |at: usize| {
        data.get(at..at + 2)
            .map(|b| u16::from_le_bytes(b.try_into().unwrap_or_default()))
    };
    if data.get(..4)? != b"\0PSF" {
        return None;
    }
    let key_table = u32_at(8)? as usize;
    let data_table = u32_at(12)? as usize;
    let entries = u32_at(16)? as usize;
    (0..entries.min(256)).find_map(|i| {
        let entry = 20 + i * 16;
        let key_start = key_table + u16_at(entry)? as usize;
        let key_end = key_start + data.get(key_start..)?.iter().position(|&b| b == 0)?;
        if data.get(key_start..key_end)? != target_key.as_bytes() {
            return None;
        }
        let len = u32_at(entry + 4)? as usize;
        let value_start = data_table + u32_at(entry + 12)? as usize;
        let raw = data.get(value_start..value_start + len)?;
        let text = String::from_utf8_lossy(raw)
            .trim_end_matches('\0')
            .trim()
            .to_owned();
        (!text.is_empty()).then_some(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("titanyx-detect-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// ISO 9660 mínima con un solo fichero en la raíz.
    pub fn fake_iso(file_name: &str, content: &[u8]) -> Vec<u8> {
        let mut iso = vec![0u8; 2048 * 20];
        let pvd = 16 * 2048;
        iso[pvd] = 1;
        iso[pvd + 1..pvd + 6].copy_from_slice(b"CD001");
        // Registro del directorio raíz: LBA 18, 2048 bytes.
        let root = pvd + 156;
        iso[root] = 34;
        iso[root + 2..root + 6].copy_from_slice(&18u32.to_le_bytes());
        iso[root + 10..root + 14].copy_from_slice(&2048u32.to_le_bytes());
        // Directorio raíz: un registro con el fichero en LBA 19.
        let dir = 18 * 2048;
        let name = file_name.as_bytes();
        let len = 33 + name.len() + (name.len() + 1) % 2;
        iso[dir] = len as u8;
        iso[dir + 2..dir + 6].copy_from_slice(&19u32.to_le_bytes());
        iso[dir + 10..dir + 14].copy_from_slice(&(content.len() as u32).to_le_bytes());
        iso[dir + 32] = name.len() as u8;
        iso[dir + 33..dir + 33 + name.len()].copy_from_slice(name);
        iso[19 * 2048..19 * 2048 + content.len()].copy_from_slice(content);
        iso
    }

    /// Convierte una ISO 2048 en BIN raw 2352 modo 2.
    fn to_raw_bin(iso: &[u8]) -> Vec<u8> {
        iso.chunks(2048)
            .flat_map(|sector| {
                let mut raw = vec![0u8; 2352];
                raw[..12].copy_from_slice(&Iso9660::SYNC);
                raw[15] = 2;
                raw[24..24 + 2048].copy_from_slice(sector);
                raw
            })
            .collect()
    }

    fn system_of(path: &Path) -> Option<String> {
        SystemDetector.classify_file(path).map(|d| d.system)
    }

    #[test]
    fn unambiguous_extensions() {
        let dir = temp_dir("ext");
        for (name, system) in [
            ("a.sfc", "snes"),
            ("b.nes", "nes"),
            ("c.gba", "gba"),
            ("d.wbfs", "wii"),
            ("e.zip", "arcade"),
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
            assert_eq!(
                system_of(&dir.join(name)).as_deref(),
                Some(system),
                "{name}"
            );
        }
        std::fs::write(dir.join("notas.txt"), b"x").unwrap();
        assert_eq!(system_of(&dir.join("notas.txt")), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn playstation_discs_by_system_cnf() {
        let dir = temp_dir("ps");
        let ps2 = fake_iso(
            "SYSTEM.CNF;1",
            b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\nVER = 1.00\r\n",
        );
        let ps1 = fake_iso("SYSTEM.CNF;1", b"BOOT = cdrom:\\SCUS_944.26;1\r\n");
        let ps3 = fake_iso("PS3_DISC.SFB;1", b".SFB");
        std::fs::write(dir.join("ps2.iso"), &ps2).unwrap();
        std::fs::write(dir.join("ps1.bin"), to_raw_bin(&ps1)).unwrap();
        std::fs::write(dir.join("ps3.iso"), &ps3).unwrap();
        assert_eq!(system_of(&dir.join("ps2.iso")).as_deref(), Some("ps2"));
        assert_eq!(system_of(&dir.join("ps1.bin")).as_deref(), Some("ps1"));
        assert_eq!(system_of(&dir.join("ps3.iso")).as_deref(), Some("ps3"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cue_consumes_its_tracks() {
        let dir = temp_dir("cue");
        let ps1 = fake_iso("SYSTEM.CNF;1", b"BOOT = cdrom:\\SLES_000.01;1\r\n");
        std::fs::write(dir.join("Juego (Track 1).bin"), to_raw_bin(&ps1)).unwrap();
        std::fs::write(dir.join("Juego (Track 2).bin"), b"audio").unwrap();
        std::fs::write(
            dir.join("Juego.cue"),
            "FILE \"Juego (Track 1).bin\" BINARY\n  TRACK 01 MODE2/2352\nFILE \"Juego (Track 2).bin\" BINARY\n  TRACK 02 AUDIO\n",
        )
        .unwrap();
        let game = SystemDetector
            .classify_file(&dir.join("Juego.cue"))
            .unwrap();
        assert_eq!(game.system, "ps1");
        assert_eq!(game.title, "Juego");
        assert_eq!(game.consumes.len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn nintendo_disc_magic_and_rvz() {
        let dir = temp_dir("nin");
        let mut gc = vec![0u8; 0x40];
        gc[0x1C..0x20].copy_from_slice(&GAMECUBE_MAGIC.to_be_bytes());
        let mut wii = vec![0u8; 0x40];
        wii[0x18..0x1C].copy_from_slice(&WII_MAGIC.to_be_bytes());
        let mut rvz = vec![0u8; 0x50];
        rvz[..4].copy_from_slice(b"RVZ\x01");
        rvz[0x48..0x4C].copy_from_slice(&2u32.to_be_bytes());
        std::fs::write(dir.join("gc.iso"), gc).unwrap();
        std::fs::write(dir.join("wii.iso"), wii).unwrap();
        std::fs::write(dir.join("wii.rvz"), rvz).unwrap();
        assert_eq!(system_of(&dir.join("gc.iso")).as_deref(), Some("gamecube"));
        assert_eq!(system_of(&dir.join("wii.iso")).as_deref(), Some("wii"));
        assert_eq!(system_of(&dir.join("wii.rvz")).as_deref(), Some("wii"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn folder_hint_resolves_unknown_iso() {
        let dir = temp_dir("hint").join("Juegos").join("PS2");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("raro.iso"), vec![0u8; 4096]).unwrap();
        assert_eq!(system_of(&dir.join("raro.iso")).as_deref(), Some("ps2"));
        // Sin pista ni cabecera reconocible: no se cataloga.
        let plain = temp_dir("nohint");
        std::fs::write(plain.join("raro.iso"), vec![0u8; 4096]).unwrap();
        assert_eq!(system_of(&plain.join("raro.iso")), None);
        // "snes" no debe confundirse con "nes".
        let snes = temp_dir("snes").join("SNES");
        std::fs::create_dir_all(&snes).unwrap();
        std::fs::write(snes.join("x.zip"), b"x").unwrap();
        assert_eq!(
            system_of(&snes.join("x.zip")).as_deref(),
            Some("arcade"),
            "zip siempre es arcade"
        );
        assert_eq!(
            hint(&snes.join("x.zip"), &[System::Nes, System::Snes]),
            Some(System::Snes)
        );
        for name in ["hint", "nohint", "snes"] {
            std::fs::remove_dir_all(temp_dir(name)).ok();
        }
    }

    fn fake_sfo(title: &str) -> Vec<u8> {
        // Cabecera (20) + 1 entrada (16) + tabla de claves + tabla de datos.
        let keys = b"TITLE\0\0\0";
        let value = format!("{title}\0");
        let key_table = 20 + 16;
        let data_table = key_table + keys.len();
        let mut sfo = Vec::new();
        sfo.extend_from_slice(b"\0PSF");
        sfo.extend_from_slice(&0x101u32.to_le_bytes());
        sfo.extend_from_slice(&(key_table as u32).to_le_bytes());
        sfo.extend_from_slice(&(data_table as u32).to_le_bytes());
        sfo.extend_from_slice(&1u32.to_le_bytes());
        sfo.extend_from_slice(&0u16.to_le_bytes()); // key_offset
        sfo.extend_from_slice(&0x0204u16.to_le_bytes()); // utf8
        sfo.extend_from_slice(&(value.len() as u32).to_le_bytes());
        sfo.extend_from_slice(&128u32.to_le_bytes());
        sfo.extend_from_slice(&0u32.to_le_bytes()); // data_offset
        sfo.extend_from_slice(keys);
        sfo.extend_from_slice(value.as_bytes());
        sfo
    }

    #[test]
    fn ps3_and_ps4_game_folders() {
        let root = temp_dir("folders");
        let ps3 = root.join("BLUS00000");
        std::fs::create_dir_all(ps3.join("PS3_GAME").join("USRDIR")).unwrap();
        std::fs::write(
            ps3.join("PS3_GAME").join("USRDIR").join("EBOOT.BIN"),
            b"SCE",
        )
        .unwrap();
        std::fs::write(
            ps3.join("PS3_GAME").join("PARAM.SFO"),
            fake_sfo("Juego de PS3"),
        )
        .unwrap();
        let game = SystemDetector.classify_dir(&ps3).unwrap();
        assert_eq!(
            (game.system.as_str(), game.title.as_str()),
            ("ps3", "Juego de PS3")
        );
        assert!(game.launch_path.ends_with("EBOOT.BIN"));

        let ps3_psn = root.join("NPUB31848");
        std::fs::create_dir_all(ps3_psn.join("USRDIR")).unwrap();
        std::fs::write(ps3_psn.join("USRDIR").join("EBOOT.BIN"), b"SCE").unwrap();
        std::fs::write(ps3_psn.join("PARAM.SFO"), fake_sfo("Juego PSN PS3")).unwrap();
        let psn = SystemDetector.classify_dir(&ps3_psn).unwrap();
        assert_eq!(
            (psn.system.as_str(), psn.title.as_str()),
            ("ps3", "Juego PSN PS3")
        );
        assert_eq!(psn.serial.as_deref(), Some("NPUB31848"));

        let ps4 = root.join("CUSA00000");
        std::fs::create_dir_all(ps4.join("sce_sys")).unwrap();
        std::fs::write(ps4.join("eboot.bin"), b"ELF").unwrap();
        std::fs::write(
            ps4.join("sce_sys").join("param.sfo"),
            fake_sfo("Juego de PS4"),
        )
        .unwrap();
        let game = SystemDetector.classify_dir(&ps4).unwrap();
        assert_eq!(
            (game.system.as_str(), game.title.as_str()),
            ("ps4", "Juego de PS4")
        );

        assert!(SystemDetector.classify_dir(&root).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    /// Biblioteca mezclada, escaneada con el catálogo real.
    #[test]
    fn scans_a_mixed_library_tree() {
        use titanyx_library::Catalog;

        let root = temp_dir("tree");
        let library = root.join("Mis juegos");
        let write = |relative: &str, bytes: &[u8]| {
            let path = library.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write("SNES/Homebrew (World).sfc", b"rom");
        write("NES/Otro.nes", b"rom");
        write(
            "PS1/Disco/Disco.cue",
            b"FILE \"Disco.bin\" BINARY\n  TRACK 01 MODE2/2352\n",
        );
        write(
            "PS1/Disco/Disco.bin",
            &to_raw_bin(&fake_iso("SYSTEM.CNF;1", b"BOOT = cdrom:\\SLUS_000.01;1")),
        );
        write(
            "Varios/juego-ps2.iso",
            &fake_iso("SYSTEM.CNF;1", b"BOOT2 = cdrom0:\\SLUS_200.01;1"),
        );
        write("PS3/BLUS00001/PS3_GAME/USRDIR/EBOOT.BIN", b"SCE");
        write(
            "PS3/BLUS00001/PS3_GAME/PARAM.SFO",
            &fake_sfo("Mi juego PS3"),
        );
        write(
            "PS3/BLUS00001/PS3_GAME/USRDIR/data/nivel1.dat",
            b"no es un juego",
        );
        write("Varios/leeme.txt", b"texto");

        let mut catalog = Catalog::open(&root.join("lib.sqlite")).unwrap();
        catalog.add_folder(&library).unwrap();
        let report = catalog
            .scan_folder(&library, &SystemDetector, |_| {})
            .unwrap();
        assert_eq!(report.games, 5);

        let mut counts = catalog.count_by_system().unwrap();
        counts.sort();
        let expected = [("nes", 1), ("ps1", 1), ("ps2", 1), ("ps3", 1), ("snes", 1)];
        assert_eq!(counts, expected.map(|(s, n)| (s.to_owned(), n)));

        let ps1 = catalog.page("ps1", "", 10).unwrap();
        assert!(
            ps1[0].path.ends_with("Disco.cue"),
            "se lanza el .cue, no el .bin"
        );
        let ps3 = catalog.page("ps3", "", 10).unwrap();
        assert_eq!(ps3[0].title, "Mi juego PS3");

        drop(catalog);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn extracts_ps1_serial_from_cue_and_bin() {
        let root = temp_dir("ps1-serial");
        let cue = root.join("CTR.cue");
        let bin = root.join("CTR.bin");
        std::fs::write(&cue, "FILE \"CTR.bin\" BINARY\n  TRACK 01 MODE2/2352\n").unwrap();
        std::fs::write(
            &bin,
            to_raw_bin(&fake_iso(
                "SYSTEM.CNF;1",
                b"BOOT = cdrom:\\SCES_021.05;1\r\n",
            )),
        )
        .unwrap();

        assert_eq!(ps1_disc_serial(&bin).as_deref(), Some("SCES-02105"));
        assert_eq!(ps1_disc_serial(&cue).as_deref(), Some("SCES-02105"));
        assert_eq!(
            normalize_ps1_serial("cdrom:\\SLES_012.37;1").as_deref(),
            Some("SLES-01237")
        );
        assert_eq!(
            clean_display_title(
                "CTR - Crash Team Racing (Europe) (En,Fr,De,Es,It,Nl) (EDC)",
                "ps1"
            ),
            "CTR - Crash Team Racing"
        );
        assert_eq!(
            clean_display_title("Tekken 3 (Europe) (Alt)", "ps1"),
            "Tekken 3"
        );
        assert_eq!(clean_display_title("mslug", "arcade"), "Metal Slug");
        assert_eq!(
            clean_display_title("kof2002", "arcade"),
            "The King of Fighters 2002"
        );
        assert_eq!(
            clean_display_title("sfiii3", "arcade"),
            "Street Fighter III: 3rd Strike"
        );

        std::fs::remove_dir_all(&root).ok();
    }
}
