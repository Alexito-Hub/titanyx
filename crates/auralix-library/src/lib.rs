//! El catálogo vive en SQLite, no en RAM: la UI pide páginas de resultados
//! y solo mantiene en memoria lo visible.
//!
//! Este crate no sabe de sistemas concretos: quien escanea aporta un
//! [`Classifier`] (lo implementa `auralix-launcher`).

mod hash;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusqlite::{Connection, OptionalExtension, params};

pub use hash::{Hashes, hash_file};

/// Solo se hashean ficheros hasta este tamaño (cartuchos). Las imágenes de
/// disco se identifican por cabecera/serial: hashear una ISO de PS2 de 4 GB
/// costaría minutos de disco sin aportar nada.
pub const HASH_LIMIT: u64 = 64 * 1024 * 1024;

/// Ficheros procesados entre commits: la UI ve el progreso sin esperar al final.
const COMMIT_EVERY: u32 = 200;

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("SQLite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct GameEntry {
    pub id: i64,
    pub system: String,
    pub path: String,
    pub title: String,
    pub crc32: Option<u32>,
    pub boxart: Option<String>,
}

/// Resultado de clasificar un fichero o una carpeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    /// Identificador estable del sistema (p. ej. `"snes"`).
    pub system: String,
    pub title: String,
    /// Lo que se pasa al emulador (fichero de ROM, `.cue`, `EBOOT.BIN`…).
    pub launch_path: PathBuf,
    /// Ficheros que forman parte de este juego y no deben catalogarse solos
    /// (p. ej. los `.bin` referenciados por un `.cue`).
    pub consumes: Vec<PathBuf>,
}

pub trait Classifier {
    /// Carpetas que son un juego completo (PS3/PS4 instalados): se registran
    /// y su interior (miles de ficheros) no se recorre.
    fn classify_dir(&self, dir: &Path) -> Option<Detected>;
    fn classify_file(&self, file: &Path) -> Option<Detected>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    pub folder: PathBuf,
    pub files_seen: u64,
    pub games: u32,
    pub added_or_changed: u32,
    pub removed: u32,
}

#[derive(Debug)]
pub struct Catalog {
    conn: Connection,
}

const SCHEMA_V0: &str = "
CREATE TABLE IF NOT EXISTS games (
    id         INTEGER PRIMARY KEY,
    system     TEXT    NOT NULL,
    path       TEXT    NOT NULL UNIQUE,
    size       INTEGER NOT NULL,
    mtime      INTEGER NOT NULL,
    crc32      INTEGER,
    sha1       TEXT,
    title      TEXT    NOT NULL,
    boxart     TEXT,
    scraped_at INTEGER
);
CREATE INDEX IF NOT EXISTS games_system_title ON games(system, title);
CREATE INDEX IF NOT EXISTS games_pending_scrape ON games(scraped_at) WHERE scraped_at IS NULL;
";

/// v1: carpetas de biblioteca y barrido de juegos borrados del disco.
const MIGRATION_V1: &str = "
ALTER TABLE games ADD COLUMN folder TEXT;
ALTER TABLE games ADD COLUMN seen_scan INTEGER NOT NULL DEFAULT 0;
CREATE INDEX games_folder ON games(folder, seen_scan);
CREATE TABLE folders (
    path     TEXT PRIMARY KEY,
    added_at INTEGER NOT NULL
);
";

impl Catalog {
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        let conn = Connection::open(path)?;
        // WAL: la UI lee mientras el escáner y el scraper escriben.
        // busy_timeout: dos escritores (escáner y scraper) se esperan en vez de fallar.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -2048;
             PRAGMA temp_store = FILE;
             PRAGMA busy_timeout = 5000;",
        )?;
        conn.execute_batch(SCHEMA_V0)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 1 {
            conn.execute_batch(&format!("BEGIN; {MIGRATION_V1} PRAGMA user_version = 1; COMMIT;"))?;
        }
        Ok(Self { conn })
    }

    // --- Carpetas ------------------------------------------------------------

    pub fn folders(&self) -> Result<Vec<PathBuf>, LibraryError> {
        let mut stmt = self.conn.prepare_cached("SELECT path FROM folders ORDER BY path")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.map(|r| r.map(PathBuf::from)).collect::<Result<_, _>>()?)
    }

    /// Devuelve `false` si la carpeta ya estaba.
    pub fn add_folder(&self, folder: &Path) -> Result<bool, LibraryError> {
        let inserted = self.conn.execute(
            "INSERT OR IGNORE INTO folders (path, added_at) VALUES (?1, ?2)",
            params![folder.to_string_lossy(), unix_now()],
        )?;
        Ok(inserted > 0)
    }

    /// Quita la carpeta y sus juegos del catálogo (no toca el disco).
    pub fn remove_folder(&self, folder: &Path) -> Result<usize, LibraryError> {
        let folder = folder.to_string_lossy();
        let removed = self.conn.execute("DELETE FROM games WHERE folder = ?1", params![folder])?;
        self.conn.execute("DELETE FROM folders WHERE path = ?1", params![folder])?;
        Ok(removed)
    }

    // --- Escaneo -------------------------------------------------------------

    /// Escaneo incremental de una carpeta:
    /// - fichero sin cambios (ruta + tamaño + mtime) → solo se marca como visto;
    /// - nuevo o modificado → se clasifica, se hashea si es pequeño y se guarda;
    /// - lo que estaba catalogado en esta carpeta y ya no existe → se borra.
    pub fn scan_folder(
        &mut self,
        root: &Path,
        classifier: &dyn Classifier,
        mut on_progress: impl FnMut(&ScanReport),
    ) -> Result<ScanReport, LibraryError> {
        let folder_key = root.to_string_lossy().into_owned();
        let scan_id: i64 = self.conn.query_row("SELECT COALESCE(MAX(seen_scan), 0) + 1 FROM games", [], |r| r.get(0))?;
        let mut report = ScanReport { folder: root.to_path_buf(), ..Default::default() };
        let mut consumed: HashSet<PathBuf> = HashSet::new();
        let mut pending = 0u32;

        // `.cue`/`.m3u` primero dentro de cada carpeta: así sus `.bin` ya
        // están en `consumed` cuando el recorrido llega a ellos.
        let mut walker = walkdir::WalkDir::new(root)
            .follow_links(false)
            .sort_by(|a, b| sort_key(a.path()).cmp(&sort_key(b.path())))
            .into_iter();

        let mut tx = self.conn.transaction()?;
        while let Some(entry) = walker.next() {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let detected = if entry.file_type().is_dir() {
                match classifier.classify_dir(path) {
                    Some(game) => {
                        walker.skip_current_dir();
                        Some(game)
                    }
                    None => None,
                }
            } else if entry.file_type().is_file() {
                report.files_seen += 1;
                if consumed.contains(path) { None } else { classifier.classify_file(path) }
            } else {
                None
            };
            let Some(game) = detected else { continue };
            consumed.extend(game.consumes.iter().cloned());

            if upsert_game(&tx, &game, &folder_key, scan_id)? {
                report.added_or_changed += 1;
            }
            report.games += 1;
            pending += 1;
            if pending >= COMMIT_EVERY {
                tx.commit()?;
                on_progress(&report);
                tx = self.conn.transaction()?;
                pending = 0;
            }
        }
        report.removed = tx.execute(
            "DELETE FROM games WHERE folder = ?1 AND seen_scan <> ?2",
            params![folder_key, scan_id],
        )? as u32;
        tx.commit()?;
        on_progress(&report);
        Ok(report)
    }

    // --- Consultas -------------------------------------------------------------

    /// Paginación por cursor (keyset): coste constante aunque haya 50 000 juegos.
    pub fn page(&self, system: &str, after_title: &str, limit: u32) -> Result<Vec<GameEntry>, LibraryError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, system, path, title, crc32, boxart FROM games
             WHERE system = ?1 AND title > ?2 ORDER BY title LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![system, after_title, limit], map_entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn count_by_system(&self) -> Result<Vec<(String, u32)>, LibraryError> {
        let mut stmt = self.conn.prepare_cached("SELECT system, COUNT(*) FROM games GROUP BY system")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Lote de juegos sin metadatos, para alimentar al scraper sin cargarlo todo.
    pub fn pending_scrape(&self, limit: u32) -> Result<Vec<GameEntry>, LibraryError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, system, path, title, crc32, boxart FROM games
             WHERE scraped_at IS NULL LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], map_entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn mark_scraped(&self, id: i64, boxart: Option<&str>, now_unix: i64) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE games SET boxart = ?2, scraped_at = ?3 WHERE id = ?1",
            params![id, boxart, now_unix],
        )?;
        Ok(())
    }
}

/// Inserta o actualiza; devuelve `true` si el juego es nuevo o cambió.
fn upsert_game(tx: &rusqlite::Transaction<'_>, game: &Detected, folder: &str, scan_id: i64) -> Result<bool, LibraryError> {
    let meta = std::fs::metadata(&game.launch_path)?;
    let size = meta.len() as i64;
    let mtime = meta.modified()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let path = game.launch_path.to_string_lossy();

    let unchanged: Option<i64> = tx
        .query_row(
            "SELECT id FROM games WHERE path = ?1 AND size = ?2 AND mtime = ?3 AND system = ?4",
            params![path, size, mtime, game.system],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = unchanged {
        tx.execute("UPDATE games SET seen_scan = ?2, folder = ?3 WHERE id = ?1", params![id, scan_id, folder])?;
        return Ok(false);
    }

    let hashes = if meta.len() <= HASH_LIMIT { Some(hash_file(&game.launch_path)?) } else { None };
    tx.execute(
        "INSERT INTO games (system, path, size, mtime, crc32, sha1, title, folder, seen_scan)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(path) DO UPDATE SET
           system = excluded.system, size = excluded.size, mtime = excluded.mtime,
           crc32 = excluded.crc32, sha1 = excluded.sha1, title = excluded.title,
           folder = excluded.folder, seen_scan = excluded.seen_scan, scraped_at = NULL",
        params![
            game.system,
            path,
            size,
            mtime,
            hashes.as_ref().map(|h| h.crc32),
            hashes.as_ref().map(Hashes::sha1_hex),
            game.title,
            folder,
            scan_id
        ],
    )?;
    Ok(true)
}

fn map_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<GameEntry> {
    Ok(GameEntry {
        id: row.get(0)?,
        system: row.get(1)?,
        path: row.get(2)?,
        title: row.get(3)?,
        crc32: row.get(4)?,
        boxart: row.get(5)?,
    })
}

fn sort_key(path: &Path) -> (bool, std::ffi::OsString) {
    let is_index = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cue") || e.eq_ignore_ascii_case("m3u"));
    (!is_index, path.file_name().map(|n| n.to_ascii_lowercase()).unwrap_or_default())
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clasificador mínimo: `.sfc` → snes; `.cue` consume su `.bin`.
    struct Simple;

    impl Classifier for Simple {
        fn classify_dir(&self, _dir: &Path) -> Option<Detected> {
            None
        }
        fn classify_file(&self, file: &Path) -> Option<Detected> {
            let ext = file.extension()?.to_str()?.to_ascii_lowercase();
            let title = file.file_stem()?.to_string_lossy().into_owned();
            let (system, consumes) = match ext.as_str() {
                "sfc" => ("snes", vec![]),
                "cue" => ("ps1", vec![file.with_extension("bin")]),
                "bin" => ("bin-suelto", vec![]),
                _ => return None,
            };
            Some(Detected { system: system.into(), title, launch_path: file.to_path_buf(), consumes })
        }
    }

    #[test]
    fn scans_incrementally_and_sweeps_deleted_files() {
        let dir = std::env::temp_dir().join(format!("auralix-lib-{}", std::process::id()));
        let roms = dir.join("roms");
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::write(roms.join("Juego A.sfc"), b"A").unwrap();
        std::fs::write(roms.join("Juego B.sfc"), b"B").unwrap();
        std::fs::write(roms.join("Disco.bin"), b"BIN").unwrap();
        std::fs::write(roms.join("Disco.cue"), b"FILE \"Disco.bin\" BINARY").unwrap();
        std::fs::write(roms.join("notas.txt"), b"x").unwrap();

        let mut catalog = Catalog::open(&dir.join("lib.sqlite")).unwrap();
        assert!(catalog.add_folder(&roms).unwrap());
        assert!(!catalog.add_folder(&roms).unwrap(), "duplicada");

        let first = catalog.scan_folder(&roms, &Simple, |_| {}).unwrap();
        assert_eq!((first.games, first.added_or_changed, first.removed), (3, 3, 0));
        assert_eq!(first.files_seen, 5);
        let snes = catalog.page("snes", "", 10).unwrap();
        assert_eq!(snes.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["Juego A", "Juego B"]);
        assert!(snes[0].crc32.is_some(), "cartuchos pequeños se hashean");
        assert_eq!(catalog.page("ps1", "", 10).unwrap().len(), 1);
        assert!(catalog.page("bin-suelto", "", 10).unwrap().is_empty(), "el .bin lo consume el .cue");

        // Segundo escaneo sin cambios: nada nuevo.
        let second = catalog.scan_folder(&roms, &Simple, |_| {}).unwrap();
        assert_eq!((second.games, second.added_or_changed, second.removed), (3, 0, 0));

        // Borrar un fichero del disco lo quita del catálogo.
        std::fs::remove_file(roms.join("Juego B.sfc")).unwrap();
        let third = catalog.scan_folder(&roms, &Simple, |_| {}).unwrap();
        assert_eq!((third.games, third.removed), (2, 1));

        // Quitar la carpeta borra sus juegos del catálogo, no del disco.
        assert_eq!(catalog.remove_folder(&roms).unwrap(), 2);
        assert!(catalog.folders().unwrap().is_empty());
        assert!(roms.join("Juego A.sfc").exists());

        drop(catalog);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migrates_a_v0_database() {
        let dir = std::env::temp_dir().join(format!("auralix-mig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("old.sqlite");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(SCHEMA_V0).unwrap();
            conn.execute(
                "INSERT INTO games (system, path, size, mtime, title) VALUES ('Snes', 'x.sfc', 1, 1, 'X')",
                [],
            )
            .unwrap();
        }
        let catalog = Catalog::open(&db).unwrap();
        assert!(catalog.folders().unwrap().is_empty());
        assert_eq!(catalog.count_by_system().unwrap(), [("Snes".to_owned(), 1)]);
        drop(catalog);
        assert!(Catalog::open(&db).is_ok(), "reabrir no repite la migración");
        std::fs::remove_dir_all(&dir).ok();
    }
}
