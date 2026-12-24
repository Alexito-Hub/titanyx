//! El catálogo vive en SQLite, no en RAM: la UI pide páginas de resultados
//! y solo mantiene en memoria lo visible.
//!
//! Este crate no sabe de sistemas concretos: quien escanea aporta un
//! [`Classifier`] (lo implementa `titanyx-launcher`).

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
    pub size: u64,
    pub crc32: Option<u32>,
    pub boxart: Option<String>,
    pub serial: Option<String>,
    pub preferred_core: Option<String>,
}

/// Resultado de clasificar un fichero o una carpeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detected {
    /// Identificador estable del sistema (p. ej. `"snes"`).
    pub system: String,
    pub title: String,
    /// Identificador oficial del juego si se conoce (p. ej. `BCUS98174`, `CUSA00900`).
    pub serial: Option<String>,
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

/// v2: identificador de disco/título (PS1/PS2/PS3/PS4) y motor preferido por juego (Arcade).
const MIGRATION_V2: &str = "
ALTER TABLE games ADD COLUMN serial TEXT;
ALTER TABLE games ADD COLUMN preferred_core TEXT;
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
            conn.execute_batch(&format!(
                "BEGIN; {MIGRATION_V1} PRAGMA user_version = 1; COMMIT;"
            ))?;
        }
        if version < 2 {
            conn.execute_batch(&format!(
                "BEGIN; {MIGRATION_V2} PRAGMA user_version = 2; COMMIT;"
            ))?;
        }
        Ok(Self { conn })
    }

    /// Sustituye el prefijo `old` por `new` en todas las columnas de texto de
    /// todas las tablas (rutas absolutas guardadas). Se usa al mover la
    /// carpeta de datos. Devuelve cuántos valores cambiaron.
    pub fn rewrite_path_prefix(&self, old: &str, new: &str) -> Result<usize, LibraryError> {
        if old.is_empty() || old == new {
            return Ok(0);
        }
        let tables: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut changed = 0;
        let tx = self.conn.unchecked_transaction()?;
        for table in tables {
            let columns: Vec<String> = {
                let mut stmt = tx.prepare(&format!(
                    "PRAGMA table_info(\"{}\")",
                    table.replace('"', "\"\"")
                ))?;
                stmt.query_map([], |row| {
                    Ok((row.get::<_, String>(1)?, row.get::<_, String>(2)?))
                })?
                .filter_map(Result::ok)
                .filter(|(_, kind)| kind.is_empty() || kind.to_ascii_uppercase().contains("TEXT"))
                .map(|(name, _)| name)
                .collect()
            };
            for column in columns {
                let (t, c) = (table.replace('"', "\"\""), column.replace('"', "\"\""));
                // Comparación exacta del prefijo (sin LIKE: las rutas contienen `_` y `%`).
                changed += tx.execute(
                    &format!(
                        "UPDATE \"{t}\" SET \"{c}\" = ?2 || substr(\"{c}\", length(?1) + 1)
                         WHERE typeof(\"{c}\") = 'text' AND substr(\"{c}\", 1, length(?1)) = ?1"
                    ),
                    params![old, new],
                )?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    // --- Carpetas ------------------------------------------------------------

    pub fn folders(&self) -> Result<Vec<PathBuf>, LibraryError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT path FROM folders ORDER BY path")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows
            .map(|r| r.map(PathBuf::from))
            .collect::<Result<_, _>>()?)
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
        let removed = self
            .conn
            .execute("DELETE FROM games WHERE folder = ?1", params![folder])?;
        self.conn
            .execute("DELETE FROM folders WHERE path = ?1", params![folder])?;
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
        let scan_id: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(seen_scan), 0) + 1 FROM games",
            [],
            |r| r.get(0),
        )?;
        let mut report = ScanReport {
            folder: root.to_path_buf(),
            ..Default::default()
        };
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
                if consumed.contains(path) {
                    None
                } else {
                    classifier.classify_file(path)
                }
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
    pub fn page(
        &self,
        system: &str,
        after_title: &str,
        limit: u32,
    ) -> Result<Vec<GameEntry>, LibraryError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
             WHERE system = ?1 AND title > ?2 ORDER BY title LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![system, after_title, limit], map_entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Búsqueda filtrada por consola opcional y texto (para el gestor de juegos).
    pub fn query_games(
        &self,
        system: Option<&str>,
        search: &str,
        limit: u32,
    ) -> Result<Vec<GameEntry>, LibraryError> {
        let needle = search.trim();
        let like = format!("%{}%", needle.replace('%', "\\%").replace('_', "\\_"));
        match (system, needle.is_empty()) {
            (None, true) => {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
                     ORDER BY title COLLATE NOCASE LIMIT ?1",
                )?;
                let rows = stmt.query_map(params![limit], map_entry)?;
                Ok(rows.collect::<Result<_, _>>()?)
            }
            (Some(sys), true) => {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
                     WHERE system = ?1 ORDER BY title COLLATE NOCASE LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![sys, limit], map_entry)?;
                Ok(rows.collect::<Result<_, _>>()?)
            }
            (None, false) => {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
                     WHERE title LIKE ?1 ESCAPE '\\' ORDER BY title COLLATE NOCASE LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![like, limit], map_entry)?;
                Ok(rows.collect::<Result<_, _>>()?)
            }
            (Some(sys), false) => {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
                     WHERE system = ?1 AND title LIKE ?2 ESCAPE '\\'
                     ORDER BY title COLLATE NOCASE LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![sys, like, limit], map_entry)?;
                Ok(rows.collect::<Result<_, _>>()?)
            }
        }
    }

    /// Espacio total ocupado por los juegos catalogados en bytes.
    pub fn total_storage_bytes(&self) -> Result<u64, LibraryError> {
        let total: i64 =
            self.conn
                .query_row("SELECT COALESCE(SUM(size), 0) FROM games", [], |row| {
                    row.get(0)
                })?;
        Ok(total.max(0) as u64)
    }

    /// Elimina un juego individual del catálogo y devuelve sus datos para limpiar el disco.
    pub fn remove_game(&self, id: i64) -> Result<Option<GameEntry>, LibraryError> {
        let entry = self
            .conn
            .query_row(
                "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games WHERE id = ?1",
                params![id],
                map_entry,
            )
            .optional()?;
        if entry.is_some() {
            self.conn
                .execute("DELETE FROM games WHERE id = ?1", params![id])?;
        }
        Ok(entry)
    }

    /// Guarda o borra el motor preferido de un juego concreto (p. ej. `fbneo`, `mame2003_plus`, `mame`).
    pub fn set_preferred_core(&self, id: i64, core: Option<&str>) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE games SET preferred_core = ?2 WHERE id = ?1",
            params![id, core],
        )?;
        Ok(())
    }

    pub fn count_by_system(&self) -> Result<Vec<(String, u32)>, LibraryError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT system, COUNT(*) FROM games GROUP BY system")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Lote de juegos sin metadatos, para alimentar al scraper sin cargarlo todo.
    pub fn pending_scrape(&self, limit: u32) -> Result<Vec<GameEntry>, LibraryError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, system, path, title, size, crc32, boxart, serial, preferred_core FROM games
             WHERE scraped_at IS NULL LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit], map_entry)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn mark_scraped(
        &self,
        id: i64,
        boxart: Option<&str>,
        now_unix: i64,
    ) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE games SET boxart = ?2, scraped_at = ?3 WHERE id = ?1",
            params![id, boxart, now_unix],
        )?;
        Ok(())
    }

    /// Olvida las carátulas heredadas de un juego ya borrado. Antes se
    /// guardaban como `<id>.png` y SQLite reutiliza los `id`: si el fichero es
    /// anterior al propio juego, no puede ser suyo.
    pub fn reset_inherited_boxart(&self) -> Result<usize, LibraryError> {
        let rows: Vec<(i64, i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, mtime, boxart FROM games WHERE boxart IS NOT NULL")?;
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<_, _>>()?
        };
        let mut count = 0;
        for (id, game_mtime, boxart) in rows {
            let cover = Path::new(&boxart);
            if cover
                .file_stem()
                .is_none_or(|stem| stem.to_string_lossy() != id.to_string())
            {
                continue;
            }
            let cover_mtime = std::fs::metadata(cover)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            if cover_mtime < game_mtime {
                count += self.conn.execute(
                    "UPDATE games SET boxart = NULL, scraped_at = NULL WHERE id = ?1",
                    params![id],
                )?;
            }
        }
        Ok(count)
    }

    /// Reencola los juegos que aún no tienen carátula en disco para reintentarlos con el scraper actual.
    pub fn reset_missing_boxart(&self) -> Result<usize, LibraryError> {
        let count = self.conn.execute(
            "UPDATE games SET scraped_at = NULL WHERE boxart IS NULL OR boxart = ''",
            [],
        )?;
        Ok(count)
    }
}

/// Nombre de fichero (sin extensión) de la carátula de un juego: `id` más un
/// resumen FNV-1a de su ruta, para que dos juegos nunca compartan carátula.
pub fn boxart_stem(id: i64, path: &str) -> String {
    let hash = path.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("{id}-{hash:08x}")
}

/// Inserta o actualiza; devuelve `true` si el juego es nuevo o cambió.
fn upsert_game(
    tx: &rusqlite::Transaction<'_>,
    game: &Detected,
    folder: &str,
    scan_id: i64,
) -> Result<bool, LibraryError> {
    let meta = std::fs::metadata(&game.launch_path)?;
    let extra_bytes: u64 = game
        .consumes
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
        .sum();
    let total_bytes = meta.len().saturating_add(extra_bytes);
    let size = total_bytes as i64;
    let mtime = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let path = game.launch_path.to_string_lossy();

    let unchanged: Option<(i64, String, Option<String>)> = tx
        .query_row(
            "SELECT id, title, serial FROM games WHERE path = ?1 AND size = ?2 AND mtime = ?3 AND system = ?4",
            params![path, size, mtime, game.system],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((id, prev_title, prev_serial)) = unchanged {
        if prev_title != game.title || prev_serial != game.serial {
            tx.execute(
                "UPDATE games SET seen_scan = ?2, folder = ?3, title = ?4, serial = ?5 WHERE id = ?1",
                params![id, scan_id, folder, game.title, game.serial],
            )?;
            return Ok(true);
        }
        tx.execute(
            "UPDATE games SET seen_scan = ?2, folder = ?3 WHERE id = ?1",
            params![id, scan_id, folder],
        )?;
        return Ok(false);
    }

    let hashes = if meta.len() <= HASH_LIMIT {
        Some(hash_file(&game.launch_path)?)
    } else {
        None
    };
    tx.execute(
        "INSERT INTO games (system, path, size, mtime, crc32, sha1, title, serial, folder, seen_scan)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(path) DO UPDATE SET
           system = excluded.system, size = excluded.size, mtime = excluded.mtime,
           crc32 = excluded.crc32, sha1 = excluded.sha1, title = excluded.title,
           serial = excluded.serial, folder = excluded.folder, seen_scan = excluded.seen_scan, scraped_at = NULL",
        params![
            game.system,
            path,
            size,
            mtime,
            hashes.as_ref().map(|h| h.crc32),
            hashes.as_ref().map(Hashes::sha1_hex),
            game.title,
            game.serial,
            folder,
            scan_id
        ],
    )?;
    Ok(true)
}

fn map_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<GameEntry> {
    let raw_size: i64 = row.get(4)?;
    Ok(GameEntry {
        id: row.get(0)?,
        system: row.get(1)?,
        path: row.get(2)?,
        title: row.get(3)?,
        size: raw_size.max(0) as u64,
        crc32: row.get(5)?,
        boxart: row.get(6)?,
        serial: row.get(7)?,
        preferred_core: row.get(8)?,
    })
}

fn sort_key(path: &Path) -> (bool, std::ffi::OsString) {
    let is_index = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cue") || e.eq_ignore_ascii_case("m3u"));
    (
        !is_index,
        path.file_name()
            .map(|n| n.to_ascii_lowercase())
            .unwrap_or_default(),
    )
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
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
            Some(Detected {
                system: system.into(),
                title,
                serial: None,
                launch_path: file.to_path_buf(),
                consumes,
            })
        }
    }

    /// Un juego nuevo no hereda la carátula de otro borrado que tenía su `id`.
    #[test]
    fn forgets_covers_inherited_from_deleted_games() {
        let dir = std::env::temp_dir().join(format!("titanyx-cover-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let catalog = Catalog::open(&dir.join("library.sqlite")).unwrap();
        let far_future = unix_now() + 1_000_000;
        for (id, mtime) in [(1, 0), (2, far_future)] {
            let cover = dir.join(format!("{id}.png"));
            std::fs::write(&cover, b"png").unwrap();
            catalog
                .conn
                .execute(
                    "INSERT INTO games (id, system, path, size, mtime, title, boxart, scraped_at)
                     VALUES (?1, 'arcade', ?2, 1, ?3, 'x', ?4, 5)",
                    params![id, format!("juego-{id}"), mtime, cover.to_string_lossy()],
                )
                .unwrap();
        }
        // El 1 es anterior a su carátula (es suya); el 2 llegó después (heredada).
        assert_eq!(catalog.reset_inherited_boxart().unwrap(), 1);
        let pending = catalog.pending_scrape(10).unwrap();
        assert_eq!(pending.iter().map(|g| g.id).collect::<Vec<_>>(), [2]);
        assert_ne!(boxart_stem(2, "a.zip"), boxart_stem(2, "b.zip"));
        drop(catalog);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scans_incrementally_and_sweeps_deleted_files() {
        let dir = std::env::temp_dir().join(format!("titanyx-lib-{}", std::process::id()));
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
        assert_eq!(
            (first.games, first.added_or_changed, first.removed),
            (3, 3, 0)
        );
        assert_eq!(first.files_seen, 5);
        let snes = catalog.page("snes", "", 10).unwrap();
        assert_eq!(
            snes.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(),
            ["Juego A", "Juego B"]
        );
        assert!(snes[0].crc32.is_some(), "cartuchos pequeños se hashean");
        let ps1 = catalog.page("ps1", "", 10).unwrap();
        assert_eq!(ps1.len(), 1);
        assert!(
            ps1[0].size > 3,
            "el tamaño del .cue incluye su .bin consumido"
        );
        assert!(
            catalog.page("bin-suelto", "", 10).unwrap().is_empty(),
            "el .bin lo consume el .cue"
        );
        assert_eq!(catalog.query_games(None, "Juego", 10).unwrap().len(), 2);
        assert!(catalog.total_storage_bytes().unwrap() > 0);

        // Segundo escaneo sin cambios: nada nuevo.
        let second = catalog.scan_folder(&roms, &Simple, |_| {}).unwrap();
        assert_eq!(
            (second.games, second.added_or_changed, second.removed),
            (3, 0, 0)
        );

        // Borrar un fichero del disco lo quita del catálogo.
        std::fs::remove_file(roms.join("Juego B.sfc")).unwrap();
        let third = catalog.scan_folder(&roms, &Simple, |_| {}).unwrap();
        assert_eq!((third.games, third.removed), (2, 1));

        // Quitar un juego individual lo elimina del catálogo.
        let remaining = catalog.query_games(Some("snes"), "", 10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert!(catalog.remove_game(remaining[0].id).unwrap().is_some());
        assert!(
            catalog
                .query_games(Some("snes"), "", 10)
                .unwrap()
                .is_empty()
        );

        // Quitar la carpeta borra el resto de sus juegos del catálogo, no del disco.
        assert_eq!(catalog.remove_folder(&roms).unwrap(), 1);
        assert!(catalog.folders().unwrap().is_empty());
        assert!(roms.join("Juego A.sfc").exists());

        drop(catalog);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migrates_a_v0_database() {
        let dir = std::env::temp_dir().join(format!("titanyx-mig-{}", std::process::id()));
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
        let reopened = Catalog::open(&db).unwrap();
        let entry = &reopened.query_games(Some("Snes"), "", 10).unwrap()[0];
        reopened.set_preferred_core(entry.id, Some("mame")).unwrap();
        assert_eq!(
            reopened.query_games(Some("Snes"), "", 10).unwrap()[0]
                .preferred_core
                .as_deref(),
            Some("mame")
        );
        drop(reopened);
        std::fs::remove_dir_all(&dir).ok();
    }
}
