//! Gestión multimotor y auditoría de romsets de Arcade (FBNeo, MAME 2003-Plus, MAME).
//!
//! El gran problema de Arcade es que un `.zip` depende de la versión exacta de los
//! chips ROM para la que fue volcado. Este módulo:
//! 1. Compila y guarda en caché un índice binario compacto (`index-v1.bin`) a partir
//!    de los DATs oficiales de **FBNeo**, **MAME 2003-Plus** y **MAME**.
//! 2. Inspecciona los **CRC32 dentro del `.zip` sin descomprimirlo**.
//! 3. Elige automáticamente el motor que reconoce ese romset completo, o muestra un
//!    diagnóstico claro si falta una BIOS (`neogeo`, `pgm`, `naomi`…) o el juego padre.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

pub const DAT_CACHE_DIR: &str = "arcade-dats";
pub const DAT_INDEX_FILE: &str = "index-v1.bin";
pub const FBNEO_DAT_FILE: &str = "fbneo.xml";
pub const MAME2003_DAT_FILE: &str = "mame2003-plus.xml";
pub const MAME_DAT_FILE: &str = "mame.dat";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ArcadeEngine {
    #[default]
    Auto,
    Fbneo,
    Mame2003Plus,
    Mame,
}

impl ArcadeEngine {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Fbneo, Self::Mame2003Plus, Self::Mame];
    pub const EXPLICIT: [Self; 3] = [Self::Fbneo, Self::Mame2003Plus, Self::Mame];

    pub fn core_name(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Fbneo => Some("fbneo"),
            Self::Mame2003Plus => Some("mame2003_plus"),
            Self::Mame => Some("mame"),
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "fbneo" => Self::Fbneo,
            "mame2003_plus" | "mame2003+" => Self::Mame2003Plus,
            "mame" => Self::Mame,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::Fbneo => "FBNeo",
            Self::Mame2003Plus => "MAME 2003+",
            Self::Mame => "MAME",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::Auto => Self::Fbneo,
            Self::Fbneo => Self::Mame2003Plus,
            Self::Mame2003Plus => Self::Mame,
            Self::Mame => Self::Auto,
        }
    }

    /// Opciones libretro optimizadas para cada motor Arcade (evitan pantallas de aviso y fuerzan 44.1 kHz).
    pub fn core_options(self) -> Vec<(String, String)> {
        let pairs: &[(&str, &str)] = match self {
            Self::Fbneo => &[
                ("fbneo-diagnostic-input", "None"),
                ("fbneo-neogeo-mode", "DIPSWITCH"),
                ("fbneo-vertical-mode", "disabled"),
            ],
            Self::Mame2003Plus => &[
                ("mame2003-plus_skip_disclaimer", "enabled"),
                ("mame2003-plus_skip_warnings", "enabled"),
                ("mame2003-plus_sample_rate", "44100"),
                ("mame2003-plus_tate_mode", "disabled"),
            ],
            Self::Mame => &[
                ("mame_read_config", "disabled"),
                ("mame_write_config", "disabled"),
                ("mame_softlists_enable", "disabled"),
                ("mame_boot_from_cli", "disabled"),
                ("mame_throttle", "disabled"),
                ("mame_auto_save", "disabled"),
                ("mame_mame_paths_enable", "disabled"),
            ],
            Self::Auto => &[],
        };
        pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatEntry {
    pub description: String,
    pub cloneof: Option<String>,
    pub romof: Option<String>,
    pub rom_crcs: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArcadeDatIndex {
    pub fbneo: HashMap<String, DatEntry>,
    pub mame2003_plus: HashMap<String, DatEntry>,
    pub mame_titles: HashMap<String, String>,
}

impl ArcadeDatIndex {
    pub fn cache_dir(system_dir: &Path) -> PathBuf {
        system_dir.join(DAT_CACHE_DIR)
    }

    pub fn cache_path(system_dir: &Path) -> PathBuf {
        Self::cache_dir(system_dir).join(DAT_INDEX_FILE)
    }

    /// Carga el índice binario ya compilado o lo compila si están los XML/DAT descargados.
    pub fn load_or_build(system_dir: &Path) -> Option<Self> {
        let dir = Self::cache_dir(system_dir);
        let bin = Self::cache_path(system_dir);
        if let Ok(bytes) = std::fs::read(&bin)
            && let Ok(index) = postcard::from_bytes::<Self>(&bytes)
        {
            return Some(index);
        }
        let fbneo = std::fs::read_to_string(dir.join(FBNEO_DAT_FILE)).ok();
        let m2003 = std::fs::read_to_string(dir.join(MAME2003_DAT_FILE)).ok();
        let mame = std::fs::read_to_string(dir.join(MAME_DAT_FILE)).ok();
        if fbneo.is_none() && m2003.is_none() && mame.is_none() {
            return None;
        }
        let index = Self::build_from_raw(fbneo.as_deref(), m2003.as_deref(), mame.as_deref());
        let _ = index.save_cache(system_dir);
        Some(index)
    }

    pub fn save_cache(&self, system_dir: &Path) -> std::io::Result<()> {
        let dir = Self::cache_dir(system_dir);
        std::fs::create_dir_all(&dir)?;
        let bytes = postcard::to_stdvec(self).map_err(std::io::Error::other)?;
        let tmp = dir.join("index-v1.tmp");
        std::fs::write(&tmp, bytes)?;
        let dst = Self::cache_path(system_dir);
        if dst.exists() {
            let _ = std::fs::remove_file(&dst);
        }
        std::fs::rename(tmp, dst)
    }

    pub fn build_from_raw(
        fbneo_xml: Option<&str>,
        mame2003_xml: Option<&str>,
        mame_dat: Option<&str>,
    ) -> Self {
        Self {
            fbneo: fbneo_xml.map(parse_xml_dat).unwrap_or_default(),
            mame2003_plus: mame2003_xml.map(parse_xml_dat).unwrap_or_default(),
            mame_titles: mame_dat.map(parse_clrmame_titles).unwrap_or_default(),
        }
    }

    pub fn lookup_title(&self, stem: &str) -> Option<&str> {
        let key = stem.trim().to_ascii_lowercase();
        self.fbneo
            .get(&key)
            .or_else(|| self.mame2003_plus.get(&key))
            .map(|e| e.description.as_str())
            .or_else(|| self.mame_titles.get(&key).map(String::as_str))
    }
}

/// Nombre de un juego para enseñarlo y para buscar su carátula. Los arcade
/// llegan con el nombre del `.zip` (`neobombe`): el real sale de las listas.
pub fn game_title(raw: &str, system: &str, dats: Option<&ArcadeDatIndex>) -> String {
    let clean = crate::detect::clean_display_title(raw, system);
    let is_slug = clean.eq_ignore_ascii_case(raw.trim());
    if system == crate::System::Arcade.id()
        && is_slug
        && let Some(real) = dats.and_then(|dats| dats.lookup_title(raw))
    {
        // «Neo Bomberman (NGM-093)» o «Título / Otro título»: basta el primero.
        let first = real.split(" / ").next().unwrap_or(real);
        return crate::detect::clean_display_title(first, "");
    }
    clean
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditStatus {
    Ready,
    MissingBios(String),
    MissingParent(String),
    Incomplete { matched: usize, total: usize },
    UnknownRomset,
}

#[derive(Debug, Clone)]
pub struct ArcadeAudit {
    pub engine: ArcadeEngine,
    pub status: AuditStatus,
    pub summary: String,
    pub real_title: Option<String>,
    pub fallback_order: Vec<ArcadeEngine>,
}

/// Abre un `.zip` y lee únicamente las tablas centrales de CRC32 (sin descomprimir nada).
pub fn inspect_zip_crcs(path: &Path) -> Option<HashSet<u32>> {
    let file = File::open(path).ok()?;
    let mut zip = ZipArchive::new(file).ok()?;
    let mut crcs = HashSet::with_capacity(zip.len());
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i)
            && !entry.is_dir()
        {
            crcs.insert(entry.crc32());
        }
    }
    Some(crcs)
}

pub fn audit_romset(
    rom_path: &Path,
    system_dir: &Path,
    dat: Option<&ArcadeDatIndex>,
    preferred: ArcadeEngine,
) -> ArcadeAudit {
    let stem = rom_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let rom_dir = rom_path.parent().unwrap_or_else(|| Path::new("."));
    let zip_crcs = if rom_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        inspect_zip_crcs(rom_path)
    } else {
        None
    };

    let heuristic_engine = heuristic_engine_for(&stem);
    let mut best_engine = heuristic_engine;
    let mut best_status = AuditStatus::Ready;
    let mut best_score: i32 = -1;
    let mut real_title: Option<String> = None;

    if let Some(index) = dat {
        let mut combined_crcs = zip_crcs.clone().unwrap_or_default();

        for (engine, map) in [
            (ArcadeEngine::Fbneo, &index.fbneo),
            (ArcadeEngine::Mame2003Plus, &index.mame2003_plus),
        ] {
            let Some(entry) = map.get(&stem) else {
                continue;
            };
            if real_title.is_none() && !entry.description.is_empty() {
                real_title = Some(entry.description.clone());
            }

            // Reunir CRCs del zip propio + padre (si es clon) + BIOS (si tiene romof).
            let mut pool = combined_crcs.clone();
            let mut missing_parent = None;
            let mut missing_bios = None;

            if let Some(parent) = &entry.cloneof
                && parent != &stem
            {
                if let Some(pcrcs) = find_support_zip_crcs(parent, rom_dir, system_dir) {
                    pool.extend(pcrcs);
                } else if !all_entry_crcs_present(map.get(parent), &pool) {
                    missing_parent = Some(parent.clone());
                }
            }
            let bios_name = entry
                .romof
                .as_deref()
                .filter(|r| !entry.cloneof.as_deref().is_some_and(|c| c == *r));
            if let Some(bios) = bios_name
                && bios != stem
            {
                if let Some(bcrcs) = find_support_zip_crcs(bios, rom_dir, system_dir) {
                    pool.extend(bcrcs);
                } else if !all_entry_crcs_present(map.get(bios), &pool) {
                    missing_bios = Some(bios.to_owned());
                }
            }
            let _ = &mut combined_crcs;

            let total = entry.rom_crcs.len();
            let matched = if total == 0 {
                0
            } else {
                entry.rom_crcs.iter().filter(|c| pool.contains(c)).count()
            };

            let status = if let Some(b) = missing_bios {
                AuditStatus::MissingBios(b)
            } else if let Some(p) = missing_parent {
                AuditStatus::MissingParent(p)
            } else if total > 0 && matched == total {
                AuditStatus::Ready
            } else if total > 0 {
                AuditStatus::Incomplete { matched, total }
            } else {
                AuditStatus::Ready
            };

            let score = match &status {
                AuditStatus::Ready => {
                    10_000
                        + if engine == ArcadeEngine::Fbneo {
                            100
                        } else {
                            0
                        }
                }
                AuditStatus::MissingBios(_) => 4_000 + matched as i32,
                AuditStatus::MissingParent(_) => 3_500 + matched as i32,
                AuditStatus::Incomplete { matched, total } => {
                    1_000 + ((*matched as i32 * 500) / (*total as i32).max(1))
                }
                AuditStatus::UnknownRomset => 0,
            };

            if score > best_score {
                best_score = score;
                best_engine = engine;
                best_status = status;
            }
        }

        // Si no está completo en FBNeo ni MAME 2003+ pero existe en MAME actual, priorizar MAME.
        if best_score < 10_000
            && let Some(title) = index.mame_titles.get(&stem)
        {
            if real_title.is_none() && !title.is_empty() {
                real_title = Some(title.clone());
            }
            if best_score < 2_000 {
                best_engine = ArcadeEngine::Mame;
                best_status = check_known_bios_need(&stem, rom_dir, system_dir, zip_crcs.as_ref());
                best_score = 5_000;
            }
        }

        if best_score < 0 {
            best_status = check_known_bios_need(&stem, rom_dir, system_dir, zip_crcs.as_ref());
            if best_status == AuditStatus::Ready {
                best_status = AuditStatus::UnknownRomset;
            }
        }
    } else {
        best_status = check_known_bios_need(&stem, rom_dir, system_dir, zip_crcs.as_ref());
    }

    let chosen = if preferred == ArcadeEngine::Auto {
        best_engine
    } else {
        preferred
    };
    let mut fallback_order = Vec::with_capacity(3);
    fallback_order.push(chosen);
    for candidate in [
        best_engine,
        ArcadeEngine::Fbneo,
        ArcadeEngine::Mame2003Plus,
        ArcadeEngine::Mame,
    ] {
        if candidate != ArcadeEngine::Auto && !fallback_order.contains(&candidate) {
            fallback_order.push(candidate);
        }
    }

    let summary = match &best_status {
        AuditStatus::Ready => format!("Listo con {}", chosen.label()),
        AuditStatus::MissingBios(b) => format!("Falta BIOS {b}.zip en Sistema/Arcade"),
        AuditStatus::MissingParent(p) => format!("Este clon necesita el romset padre {p}.zip"),
        AuditStatus::Incomplete { matched, total } => {
            format!(
                "Romset parcial ({matched}/{total} chips para {}) — prueba cambiar de motor",
                best_engine.label()
            )
        }
        AuditStatus::UnknownRomset => {
            format!(
                "Romset no reconocido en caché · probando {}",
                chosen.label()
            )
        }
    };

    ArcadeAudit {
        engine: chosen,
        status: best_status,
        summary,
        real_title,
        fallback_order,
    }
}

fn find_support_zip_crcs(name: &str, rom_dir: &Path, system_dir: &Path) -> Option<HashSet<u32>> {
    let fname = format!("{name}.zip");
    for base in [
        rom_dir.to_path_buf(),
        system_dir.to_path_buf(),
        system_dir.join("fbneo"),
        system_dir.join("mame"),
    ] {
        let candidate = base.join(&fname);
        if candidate.is_file()
            && let Some(crcs) = inspect_zip_crcs(&candidate)
        {
            return Some(crcs);
        }
    }
    None
}

fn all_entry_crcs_present(entry: Option<&DatEntry>, pool: &HashSet<u32>) -> bool {
    let Some(entry) = entry else { return false };
    !entry.rom_crcs.is_empty() && entry.rom_crcs.iter().all(|c| pool.contains(c))
}

fn check_known_bios_need(
    stem: &str,
    rom_dir: &Path,
    system_dir: &Path,
    zip_crcs: Option<&HashSet<u32>>,
) -> AuditStatus {
    // sfix.sfix = 0xc2ea0cfd (BIOS Neo Geo integrada directamente por nuestro plugin).
    const NEOGEO_SFIX_CRC: u32 = 0xc2ea_0cfd;
    let is_neogeo = [
        "mslug", "kof", "garou", "samsho", "fatfury", "rbff", "lastbl", "wjammers", "shocktro",
        "blazstar", "pulstar", "pbobbl", "sengoku", "sonicwi", "aof", "spinmast", "turfmast",
        "twinspri", "wakuwak", "matrim", "rotd", "svc", "neobombe", "viewpoin", "nam1975",
        "maglord", "cyberlip", "tophuntr", "burningf", "mutnat", "roboarmy", "eightman",
    ]
    .iter()
    .any(|p| stem.starts_with(p));
    if is_neogeo {
        let merged = zip_crcs.is_some_and(|c| c.contains(&NEOGEO_SFIX_CRC));
        if !merged && find_support_zip_crcs("neogeo", rom_dir, system_dir).is_none() {
            return AuditStatus::MissingBios("neogeo".into());
        }
    } else if stem.starts_with("kov")
        || stem.starts_with("ddp2")
        || stem.starts_with("martmast")
        || stem.starts_with("orlegend")
    {
        if find_support_zip_crcs("pgm", rom_dir, system_dir).is_none() {
            return AuditStatus::MissingBios("pgm".into());
        }
    } else if stem.starts_with("ikaruga") || stem.starts_with("mvsc2") || stem.starts_with("cvs") {
        if find_support_zip_crcs("naomi", rom_dir, system_dir).is_none() {
            return AuditStatus::MissingBios("naomi".into());
        }
    }
    AuditStatus::Ready
}

fn heuristic_engine_for(stem: &str) -> ArcadeEngine {
    const MAME_ONLY_PREFIXES: &[&str] = &[
        "tekken", "souledge", "soulclbr", "mvsc2", "cvs", "capvs", "ikaruga", "daytona", "scud",
        "virtuaf", "vf", "ki", "mk4", "nflblitz", "gauntleg", "timecris", "ridgerac", "sfex",
        "area51", "sfrush", "crusnusa", "crusnwld", "radikalb", "psyvaria", "shikigam",
    ];
    if MAME_ONLY_PREFIXES.iter().any(|p| stem.starts_with(p)) || stem == "ki2" {
        return ArcadeEngine::Mame;
    }
    const MAME2003_PREFIXES: &[&str] = &["mk", "mk2", "mk3", "umk3", "nbajam", "rampage"];
    if MAME2003_PREFIXES.iter().any(|p| stem == *p) {
        return ArcadeEngine::Mame2003Plus;
    }
    ArcadeEngine::Fbneo
}

// --- Parsers ligeros sin dependencias XML externas ---

fn parse_xml_dat(text: &str) -> HashMap<String, DatEntry> {
    let mut map = HashMap::new();
    let mut cur_name: Option<String> = None;
    let mut cur_cloneof: Option<String> = None;
    let mut cur_romof: Option<String> = None;
    let mut cur_desc = String::new();
    let mut cur_crcs: Vec<u32> = Vec::new();
    let mut is_bios = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("<game ") || line.starts_with("<machine ") {
            cur_name = xml_attr(line, "name").map(|s| s.to_ascii_lowercase());
            cur_cloneof = xml_attr(line, "cloneof").map(|s| s.to_ascii_lowercase());
            cur_romof = xml_attr(line, "romof").map(|s| s.to_ascii_lowercase());
            cur_desc.clear();
            cur_crcs.clear();
            is_bios = xml_attr(line, "isbios").is_some_and(|v| v == "yes");
        } else if cur_name.is_some() && line.starts_with("<description>") {
            if let Some(end) = line.find("</description>") {
                cur_desc = decode_xml_entities(&line["<description>".len()..end]);
            }
        } else if cur_name.is_some() && line.starts_with("<rom ") {
            if xml_attr(line, "status").is_some_and(|s| s == "nodump") {
                continue;
            }
            // No exigir los chips del padre/BIOS si traen `merge="..."` para validar clones autónomos mejor.
            if let Some(hex) = xml_attr(line, "crc")
                && let Ok(crc) = u32::from_str_radix(hex.trim(), 16)
                && !cur_crcs.contains(&crc)
            {
                cur_crcs.push(crc);
            }
        } else if line == "</game>" || line == "</machine>" {
            if let Some(name) = cur_name.take()
                && !is_bios
            {
                map.insert(
                    name,
                    DatEntry {
                        description: std::mem::take(&mut cur_desc),
                        cloneof: cur_cloneof.take(),
                        romof: cur_romof.take(),
                        rom_crcs: std::mem::take(&mut cur_crcs),
                    },
                );
            }
            cur_cloneof = None;
            cur_romof = None;
            cur_desc.clear();
            cur_crcs.clear();
            is_bios = false;
        }
    }
    map
}

fn parse_clrmame_titles(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut in_game = false;
    let mut desc = String::new();
    let mut zip_stem: Option<String> = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line == "game (" || line == "machine (" {
            in_game = true;
            desc.clear();
            zip_stem = None;
        } else if in_game && line == ")" {
            if let Some(stem) = zip_stem.take()
                && !desc.is_empty()
            {
                map.insert(stem, desc.clone());
            }
            in_game = false;
        } else if in_game && line.starts_with("name \"") {
            if let Some(v) = line
                .strip_prefix("name \"")
                .and_then(|s| s.strip_suffix('"'))
            {
                desc = v.to_owned();
            }
        } else if in_game && line.starts_with("rom (") {
            if let Some(after) = line.split("name ").nth(1) {
                let first = after.trim_start();
                let raw_name = if let Some(q) = first.strip_prefix('"') {
                    q.split('"').next().unwrap_or("")
                } else {
                    first.split_whitespace().next().unwrap_or("")
                };
                if let Some(stem) = raw_name.strip_suffix(".zip") {
                    zip_stem = Some(stem.to_ascii_lowercase());
                }
            }
        }
    }
    map
}

fn xml_attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let idx = line.find(&needle)?;
    let rest = &line[idx + needle.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    use super::*;

    fn write_fake_zip(path: &Path, entries: &[(&str, &[u8])]) -> Vec<u32> {
        let file = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for (name, data) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
        inspect_zip_crcs(path).unwrap().into_iter().collect()
    }

    #[test]
    fn parses_dats_and_selects_matching_engine_by_crc32() {
        let tmp = std::env::temp_dir().join(format!("titanyx-arcade-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let rom_zip = tmp.join("mk2.zip");
        let crcs = write_fake_zip(&rom_zip, &[("uj12.l31", b"MAME2003PLUS_CHIP")]);
        let hex = format!("{:08x}", crcs[0]);

        let fbneo_xml = r#"
<datafile>
  <game name="mk2" romof="midway">
    <description>Mortal Kombat II</description>
    <rom name="uj12_fbneo.l31" size="16" crc="deadbeef"/>
  </game>
</datafile>"#;
        let mame2003_xml = format!(
            r#"
<mame>
  <game name="mk2">
    <description>Mortal Kombat II (rev L3.1)</description>
    <rom name="uj12.l31" size="17" crc="{hex}"/>
  </game>
</mame>"#
        );
        let mame_dat =
            "game (\n\tname \"Tekken 3\"\n\trom ( name tekken3.zip size 100 crc 12345678 )\n)\n";

        let index =
            ArcadeDatIndex::build_from_raw(Some(fbneo_xml), Some(&mame2003_xml), Some(mame_dat));
        assert_eq!(index.lookup_title("tekken3"), Some("Tekken 3"));

        let audit = audit_romset(&rom_zip, &tmp, Some(&index), ArcadeEngine::Auto);
        assert_eq!(audit.engine, ArcadeEngine::Mame2003Plus);
        assert_eq!(audit.status, AuditStatus::Ready);

        // Tekken 3 solo existe en MAME.dat -> debe elegir MAME aunque no tenga XML detallado.
        let tekken_zip = tmp.join("tekken3.zip");
        write_fake_zip(&tekken_zip, &[("t3.bin", b"TEKKEN3")]);
        let tekken_audit = audit_romset(&tekken_zip, &tmp, Some(&index), ArcadeEngine::Auto);
        assert_eq!(tekken_audit.engine, ArcadeEngine::Mame);

        // Un juego clon detecta si falta el padre y pasa a Ready cuando el padre está al lado.
        let clone_zip = tmp.join("mslug3h.zip");
        let clone_crcs = write_fake_zip(&clone_zip, &[("256-m1h.m1", b"CLONE")]);
        let parent_data = b"PARENT";
        let parent_crcs =
            write_fake_zip(&tmp.join("mslug3.tmp.zip"), &[("256-p1.p1", parent_data)]);
        let clone_xml = format!(
            r#"
<datafile>
  <game name="mslug3">
    <description>Metal Slug 3</description>
    <rom name="256-p1.p1" size="6" crc="{:08x}"/>
  </game>
  <game name="mslug3h" cloneof="mslug3">
    <description>Metal Slug 3 (NGH-2560)</description>
    <rom name="256-m1h.m1" size="5" crc="{:08x}"/>
  </game>
</datafile>"#,
            parent_crcs[0], clone_crcs[0]
        );
        let _ = std::fs::remove_file(tmp.join("mslug3.tmp.zip"));
        let clone_idx = ArcadeDatIndex::build_from_raw(Some(&clone_xml), None, None);
        let miss = audit_romset(&clone_zip, &tmp, Some(&clone_idx), ArcadeEngine::Auto);
        assert_eq!(miss.status, AuditStatus::MissingParent("mslug3".into()));

        write_fake_zip(&tmp.join("mslug3.zip"), &[("256-p1.p1", parent_data)]);
        let fixed = audit_romset(&clone_zip, &tmp, Some(&clone_idx), ArcadeEngine::Auto);
        assert_eq!(fixed.status, AuditStatus::Ready);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn arcade_titles_come_from_the_lists() {
        let xml = r#"<datafile>
  <game name="neobombe">
    <description>Neo Bomberman (NGM-093) / Bomber Man</description>
    <rom name="a.p1" size="1" crc="00000001"/>
  </game>
</datafile>"#;
        let dats = ArcadeDatIndex::build_from_raw(Some(xml), None, None);
        assert_eq!(
            game_title("neobombe", "arcade", Some(&dats)),
            "Neo Bomberman"
        );
        assert_eq!(game_title("mslug", "arcade", Some(&dats)), "Metal Slug");
        assert_eq!(game_title("raro", "arcade", Some(&dats)), "raro");
        assert_eq!(game_title("neobombe", "snes", Some(&dats)), "neobombe");
    }
}
