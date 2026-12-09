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

use auralix_library::{Classifier, Detected};

use crate::System;

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemDetector;

impl Classifier for SystemDetector {
    fn classify_dir(&self, dir: &Path) -> Option<Detected> {
        // PS3 (disco o descarga descomprimida): <juego>/PS3_GAME/USRDIR/EBOOT.BIN
        let eboot = dir.join("PS3_GAME").join("USRDIR").join("EBOOT.BIN");
        if eboot.is_file() {
            let title = sfo_title(&dir.join("PS3_GAME").join("PARAM.SFO")).unwrap_or_else(|| dir_name(dir));
            return Some(detected(System::Ps3, title, eboot));
        }
        // PS4 instalado: <juego>/eboot.bin + <juego>/sce_sys/param.sfo
        let sfo = dir.join("sce_sys").join("param.sfo");
        let eboot = dir.join("eboot.bin");
        if sfo.is_file() && eboot.is_file() {
            let title = sfo_title(&sfo).unwrap_or_else(|| dir_name(dir));
            return Some(detected(System::Ps4, title, eboot));
        }
        None
    }

    fn classify_file(&self, file: &Path) -> Option<Detected> {
        let ext = file.extension()?.to_str()?.to_ascii_lowercase();
        let title = file.file_stem()?.to_string_lossy().into_owned();
        let system = match ext.as_str() {
            "nes" | "fds" | "unf" | "unif" => System::Nes,
            "sfc" | "smc" | "fig" | "swc" => System::Snes,
            "gba" => System::GameBoyAdvance,
            "gcm" => System::GameCube,
            "wbfs" | "wad" => System::Wii,
            "pbp" => System::Ps1,
            "rvz" | "wia" => wia_system(file).or_else(|| hint(file, &[System::GameCube, System::Wii]))?,
            "gcz" | "ciso" => hint(file, &[System::Wii]).unwrap_or(System::GameCube),
            "zip" | "7z" => hint(file, &[System::Arcade]).unwrap_or(System::Arcade),
            "iso" | "img" => disc_system(file).or_else(|| hint(file, DISC_SYSTEMS))?,
            "chd" => chd_system(file).or_else(|| hint(file, &[System::Ps1, System::Ps2]))?,
            "cue" => return classify_cue(file, title),
            // Un .bin suelto sin .cue: solo si es una imagen de disco reconocible.
            "bin" => disc_system(file).or_else(|| hint(file, &[System::Ps1, System::Ps2]))?,
            _ => return None,
        };
        Some(detected(system, title, file.to_path_buf()))
    }
}

const DISC_SYSTEMS: &[System] = &[System::Ps1, System::Ps2, System::GameCube, System::Wii, System::Ps3];

fn detected(system: System, title: String, launch_path: PathBuf) -> Detected {
    Detected { system: system.id().to_owned(), title, launch_path, consumes: Vec::new() }
}

fn dir_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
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
    Some(Detected {
        system: system.id().to_owned(),
        title,
        launch_path: cue.to_path_buf(),
        consumes: tracks,
    })
}

// --- Pistas por nombre de carpeta ---------------------------------------------

/// Busca, desde la carpeta del fichero hacia la raíz, un nombre que
/// indique el sistema, limitado a `allowed`.
fn hint(file: &Path, allowed: &[System]) -> Option<System> {
    file.ancestors().skip(1).find_map(|dir| {
        let name = dir.file_name()?.to_string_lossy().to_ascii_lowercase();
        let compact: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let tokens: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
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

/// ISO 2048, BIN raw 2352 (modo 1 o 2), o imagen GameCube/Wii.
fn disc_system(path: &Path) -> Option<System> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 0x20];
    file.read_exact(&mut head).ok()?;
    if u32::from_be_bytes(head[0x18..0x1C].try_into().ok()?) == WII_MAGIC {
        return Some(System::Wii);
    }
    if u32::from_be_bytes(head[0x1C..0x20].try_into().ok()?) == GAMECUBE_MAGIC {
        return Some(System::GameCube);
    }

    let mut disc = Iso9660::open(file, &head)?;
    let files = disc.root_files()?;
    let find = |name: &str| files.iter().find(|f| f.name.eq_ignore_ascii_case(name));
    if find("PS3_DISC.SFB;1").is_some() {
        return Some(System::Ps3);
    }
    let cnf = find("SYSTEM.CNF;1")?;
    let text = disc.read_file(cnf.lba, cnf.size.min(4096))?;
    let text = String::from_utf8_lossy(&text).to_ascii_uppercase();
    if text.contains("BOOT2") {
        Some(System::Ps2)
    } else if text.contains("BOOT") {
        Some(System::Ps1)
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
    const SYNC: [u8; 12] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];

    fn open(file: File, head: &[u8; 0x20]) -> Option<Self> {
        let (sector_size, data_offset) = if head[..12] == Self::SYNC {
            // Sector raw de CD: 12 sync + 4 cabecera (+ 8 subcabecera en modo 2).
            (2352, if head[15] == 2 { 24 } else { 16 })
        } else {
            (2048, 0)
        };
        let mut disc = Self { file, sector_size, data_offset };
        let pvd = disc.sector(16)?;
        (pvd[0] == 1 && &pvd[1..6] == b"CD001").then_some(disc)
    }

    fn sector(&mut self, lba: u32) -> Option<[u8; 2048]> {
        let mut buffer = [0u8; 2048];
        self.file
            .seek(SeekFrom::Start(u64::from(lba) * self.sector_size + self.data_offset))
            .ok()?;
        self.file.read_exact(&mut buffer).ok()?;
        Some(buffer)
    }

    fn root_files(&mut self) -> Option<Vec<RootFile>> {
        let pvd = self.sector(16)?;
        let root = &pvd[156..156 + 34];
        let lba = u32::from_le_bytes(root[2..6].try_into().ok()?);
        let size = u32::from_le_bytes(root[10..14].try_into().ok()?);
        let sectors = size.div_ceil(2048).min(16);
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
    let data = std::fs::read(path).ok()?;
    parse_sfo_title(&data)
}

fn parse_sfo_title(data: &[u8]) -> Option<String> {
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap_or_default()));
    let u16_at = |at: usize| data.get(at..at + 2).map(|b| u16::from_le_bytes(b.try_into().unwrap_or_default()));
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
        if data.get(key_start..key_end)? != b"TITLE" {
            return None;
        }
        let len = u32_at(entry + 4)? as usize;
        let value_start = data_table + u32_at(entry + 12)? as usize;
        let raw = data.get(value_start..value_start + len)?;
        let text = String::from_utf8_lossy(raw).trim_end_matches('\0').trim().to_owned();
        (!text.is_empty()).then_some(text)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("auralix-detect-{name}-{}", std::process::id()));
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
        for (name, system) in [("a.sfc", "snes"), ("b.nes", "nes"), ("c.gba", "gba"), ("d.wbfs", "wii"), ("e.zip", "arcade")] {
            std::fs::write(dir.join(name), b"x").unwrap();
            assert_eq!(system_of(&dir.join(name)).as_deref(), Some(system), "{name}");
        }
        std::fs::write(dir.join("notas.txt"), b"x").unwrap();
        assert_eq!(system_of(&dir.join("notas.txt")), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn playstation_discs_by_system_cnf() {
        let dir = temp_dir("ps");
        let ps2 = fake_iso("SYSTEM.CNF;1", b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\nVER = 1.00\r\n");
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
        let game = SystemDetector.classify_file(&dir.join("Juego.cue")).unwrap();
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
        assert_eq!(system_of(&snes.join("x.zip")).as_deref(), Some("arcade"), "zip siempre es arcade");
        assert_eq!(hint(&snes.join("x.zip"), &[System::Nes, System::Snes]), Some(System::Snes));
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
        std::fs::write(ps3.join("PS3_GAME").join("USRDIR").join("EBOOT.BIN"), b"SCE").unwrap();
        std::fs::write(ps3.join("PS3_GAME").join("PARAM.SFO"), fake_sfo("Juego de PS3")).unwrap();
        let game = SystemDetector.classify_dir(&ps3).unwrap();
        assert_eq!((game.system.as_str(), game.title.as_str()), ("ps3", "Juego de PS3"));
        assert!(game.launch_path.ends_with("EBOOT.BIN"));

        let ps4 = root.join("CUSA00000");
        std::fs::create_dir_all(ps4.join("sce_sys")).unwrap();
        std::fs::write(ps4.join("eboot.bin"), b"ELF").unwrap();
        std::fs::write(ps4.join("sce_sys").join("param.sfo"), fake_sfo("Juego de PS4")).unwrap();
        let game = SystemDetector.classify_dir(&ps4).unwrap();
        assert_eq!((game.system.as_str(), game.title.as_str()), ("ps4", "Juego de PS4"));

        assert!(SystemDetector.classify_dir(&root).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    /// Biblioteca mezclada, escaneada con el catálogo real.
    #[test]
    fn scans_a_mixed_library_tree() {
        use auralix_library::Catalog;

        let root = temp_dir("tree");
        let library = root.join("Mis juegos");
        let write = |relative: &str, bytes: &[u8]| {
            let path = library.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write("SNES/Homebrew (World).sfc", b"rom");
        write("NES/Otro.nes", b"rom");
        write("PS1/Disco/Disco.cue", b"FILE \"Disco.bin\" BINARY\n  TRACK 01 MODE2/2352\n");
        write("PS1/Disco/Disco.bin", &to_raw_bin(&fake_iso("SYSTEM.CNF;1", b"BOOT = cdrom:\\SLUS_000.01;1")));
        write("Varios/juego-ps2.iso", &fake_iso("SYSTEM.CNF;1", b"BOOT2 = cdrom0:\\SLUS_200.01;1"));
        write("PS3/BLUS00001/PS3_GAME/USRDIR/EBOOT.BIN", b"SCE");
        write("PS3/BLUS00001/PS3_GAME/PARAM.SFO", &fake_sfo("Mi juego PS3"));
        write("PS3/BLUS00001/PS3_GAME/USRDIR/data/nivel1.dat", b"no es un juego");
        write("Varios/leeme.txt", b"texto");

        let mut catalog = Catalog::open(&root.join("lib.sqlite")).unwrap();
        catalog.add_folder(&library).unwrap();
        let report = catalog.scan_folder(&library, &SystemDetector, |_| {}).unwrap();
        assert_eq!(report.games, 5);

        let mut counts = catalog.count_by_system().unwrap();
        counts.sort();
        let expected = [("nes", 1), ("ps1", 1), ("ps2", 1), ("ps3", 1), ("snes", 1)];
        assert_eq!(counts, expected.map(|(s, n)| (s.to_owned(), n)));

        let ps1 = catalog.page("ps1", "", 10).unwrap();
        assert!(ps1[0].path.ends_with("Disco.cue"), "se lanza el .cue, no el .bin");
        let ps3 = catalog.page("ps3", "", 10).unwrap();
        assert_eq!(ps3[0].title, "Mi juego PS3");

        drop(catalog);
        std::fs::remove_dir_all(&root).ok();
    }
}
