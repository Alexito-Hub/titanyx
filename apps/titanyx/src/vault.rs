//! Bóveda interna de juegos (`data/games/<sistema>/`).
//!
//! Todos los juegos cargados o descargados se copian/extraen dentro de la bóveda
//! privada de Titanyx: así el usuario puede limpiar su carpeta `Descargas` sin
//! perder ningún juego, nunca se exponen rutas en la interfaz y el borrado de un
//! juego solo ocurre cuando el usuario lo solicita explícitamente desde Titanyx.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use titanyx_launcher::System;
use titanyx_launcher::detect::SystemDetector;
use titanyx_library::{Classifier, Detected, GameEntry};

/// Extensiones inequívocas o de imagen de consola dentro de un `.zip` / `.7z`.
const CONSOLE_EXTS_IN_ARCHIVE: &[&str] = &[
    "cue", "m3u", "iso", "chd", "pbp", "rvz", "wia", "wbfs", "wad", "gcz", "ciso", "gcm", "nes",
    "fds", "unf", "unif", "sfc", "smc", "fig", "swc", "gba", "img",
];

#[derive(Debug)]
enum Task {
    /// Copia archivos elegidos por el usuario sin tocar los originales.
    ImportFiles {
        files: Vec<PathBuf>,
        hint: Option<System>,
    },
    /// Copia todos los juegos detectados en una carpeta elegida por el usuario.
    ImportFolder {
        folder: PathBuf,
        hint: Option<System>,
    },
    /// Mueve/integra una descarga recién terminada de un plugin hacia la bóveda.
    IngestDownload {
        path: PathBuf,
        hint: Option<System>,
        job_key: Option<String>,
    },
    /// Migración inicial de carpetas antiguas de descargas (`local-plugins/*/downloads`, `homebrew`).
    MigrateLegacy { dirs: Vec<PathBuf> },
    /// Comprueba en segundo plano los discos PS1 PAL ya instalados y descarga su `.sbi` LibCrypt si falta.
    RepairPs1Sbi,
}

#[derive(Debug, Default, Clone)]
pub struct VaultSnapshot {
    pub busy: bool,
    pub progress_text: String,
    pub fraction: Option<f32>,
}

type VaultCompleted = (
    usize,
    Vec<String>,
    Vec<String>,
    Vec<(String, Result<(), String>)>,
);

#[derive(Debug, Default)]
struct Shared {
    busy: bool,
    progress_text: String,
    fraction: Option<f32>,
    /// `(juegos_importados, avisos_bios, errores, resultado_por_descarga)` acumulados desde la última lectura de la UI.
    completed: Option<VaultCompleted>,
}

#[derive(Debug, Clone)]
struct VaultDirs {
    games: PathBuf,
    system: PathBuf,
    emulators: PathBuf,
    rpcs3_dir: PathBuf,
    shadps4_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct VaultHandle {
    pub root: PathBuf,
    tx: Sender<Task>,
    shared: Arc<Mutex<Shared>>,
}

impl VaultHandle {
    pub fn spawn(
        root: PathBuf,
        system_dir: PathBuf,
        emulators_dir: PathBuf,
        rpcs3_dir: PathBuf,
        shadps4_dir: PathBuf,
        ctx: egui::Context,
    ) -> anyhow::Result<Self> {
        fs::create_dir_all(&root)?;
        fs::create_dir_all(&system_dir)?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let dirs = VaultDirs {
            games: root.clone(),
            system: system_dir,
            emulators: emulators_dir,
            rpcs3_dir,
            shadps4_dir,
        };
        let worker_shared = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("game-vault".into())
            .spawn(move || worker_loop(&dirs, &rx, &worker_shared, &ctx))?;
        Ok(Self { root, tx, shared })
    }

    pub fn import_files(&self, files: Vec<PathBuf>, hint: Option<System>) {
        if files.is_empty() {
            return;
        }
        self.mark_busy("Copiando juego a la biblioteca de Titanyx…");
        let _ = self.tx.send(Task::ImportFiles { files, hint });
    }

    pub fn import_folder(&self, folder: PathBuf, hint: Option<System>) {
        self.mark_busy("Importando juegos a la biblioteca de Titanyx…");
        let _ = self.tx.send(Task::ImportFolder { folder, hint });
    }

    pub fn ingest_download(&self, path: PathBuf, hint: Option<System>, job_key: Option<String>) {
        self.mark_busy("Guardando descarga en la biblioteca…");
        let _ = self.tx.send(Task::IngestDownload {
            path,
            hint,
            job_key,
        });
    }

    pub fn migrate_legacy(&self, dirs: Vec<PathBuf>) {
        if dirs.is_empty() {
            return;
        }
        let _ = self.tx.send(Task::MigrateLegacy { dirs });
    }

    pub fn repair_ps1_sbi(&self) {
        let _ = self.tx.send(Task::RepairPs1Sbi);
    }

    pub fn snapshot(&self) -> VaultSnapshot {
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        VaultSnapshot {
            busy: g.busy,
            progress_text: g.progress_text.clone(),
            fraction: g.fraction,
        }
    }

    pub fn take_completed(&self) -> Option<VaultCompleted> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .completed
            .take()
    }

    fn mark_busy(&self, msg: &str) {
        let mut g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        g.busy = true;
        g.progress_text = msg.to_owned();
        g.fraction = None;
    }
}

fn worker_loop(
    dirs: &VaultDirs,
    rx: &Receiver<Task>,
    shared: &Arc<Mutex<Shared>>,
    ctx: &egui::Context,
) {
    let root = &dirs.games;
    let update = |busy: bool, text: String, fraction: Option<f32>| {
        let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
        g.busy = busy;
        g.progress_text = text;
        g.fraction = fraction;
        drop(g);
        ctx.request_repaint();
    };

    let mut sbi_index: Option<Vec<(String, String)>> = None;

    while let Ok(task) = rx.recv() {
        let mut imported = 0usize;
        let mut notices = Vec::new();
        let mut errors = Vec::new();
        let mut job_outcomes: Vec<(String, Result<(), String>)> = Vec::new();

        match task {
            Task::ImportFiles { files, hint } => {
                let total = files.len().max(1);
                for (i, file) in files.iter().enumerate() {
                    let name = file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    update(
                        true,
                        format!("Guardando ({}/{total}): {name}", i + 1),
                        Some(i as f32 / total as f32),
                    );
                    match import_single_path(dirs, file, hint, false, &mut sbi_index, &mut notices)
                    {
                        Ok(n) => imported += n,
                        Err(e) => errors.push(format!("{name}: {e}")),
                    }
                }
            }
            Task::ImportFolder { folder, hint } => {
                update(true, "Analizando juegos para copiar…".to_owned(), None);
                match import_directory_copy(
                    dirs,
                    &folder,
                    hint,
                    &mut sbi_index,
                    &mut notices,
                    |done, total, label| {
                        update(
                            true,
                            format!("Copiando ({done}/{total}): {label}"),
                            Some(done as f32 / total.max(1) as f32),
                        );
                    },
                ) {
                    Ok(n) => imported += n,
                    Err(e) => errors.push(e),
                }
            }
            Task::IngestDownload {
                path,
                hint,
                job_key,
            } => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                update(true, format!("Integrando en biblioteca: {name}"), None);
                match import_single_path(dirs, &path, hint, true, &mut sbi_index, &mut notices) {
                    Ok(n) => {
                        imported += n;
                        if let Some(key) = job_key {
                            if n > 0 || !notices.is_empty() {
                                job_outcomes.push((key, Ok(())));
                            } else {
                                let msg = format!("{name}: no se encontró ningún juego compatible");
                                errors.push(msg.clone());
                                job_outcomes.push((key, Err(msg)));
                            }
                        }
                    }
                    Err(e) => {
                        let msg = format!("{name}: {e}");
                        errors.push(msg.clone());
                        if let Some(key) = job_key {
                            job_outcomes.push((key, Err(msg)));
                        }
                    }
                }
                let _ = cleanup_orphan_bin_duplicates(root);
            }
            Task::MigrateLegacy { dirs: legacy_dirs } => {
                for dir in legacy_dirs {
                    if !dir.exists() || dir == *root {
                        continue;
                    }
                    if let Ok(n) = migrate_legacy_dir(dirs, &dir, &mut sbi_index, &mut notices) {
                        imported += n;
                    }
                }
                let _ = cleanup_orphan_bin_duplicates(root);
            }
            Task::RepairPs1Sbi => {
                let cleaned = cleanup_orphan_bin_duplicates(root);
                let ps1_dir = root.join(System::Ps1.id());
                if ps1_dir.is_dir() {
                    let fixed = repair_ps1_sbi_in_dir(&ps1_dir, &mut sbi_index);
                    if fixed > 0 {
                        tracing::info!(
                            fixed,
                            "archivos .sbi LibCrypt completados en la biblioteca PS1"
                        );
                    }
                }
                if cleaned > 0 {
                    tracing::info!(
                        cleaned,
                        "pistas .bin huérfanas duplicadas eliminadas de la bóveda"
                    );
                    notices.push("Biblioteca limpiada: duplicado huérfano eliminado".to_owned());
                } else {
                    continue;
                }
            }
        }

        let still_queued = !rx.is_empty();
        {
            let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
            if !still_queued {
                g.busy = false;
                g.progress_text.clear();
                g.fraction = None;
            }
            if imported > 0 || !notices.is_empty() || !errors.is_empty() || !job_outcomes.is_empty()
            {
                match g.completed.as_mut() {
                    Some((prev_n, prev_not, prev_err, prev_jobs)) => {
                        *prev_n += imported;
                        prev_not.extend(notices);
                        prev_err.extend(errors);
                        prev_jobs.extend(job_outcomes);
                    }
                    None => g.completed = Some((imported, notices, errors, job_outcomes)),
                }
            }
        }
        ctx.request_repaint();
    }
}

/// Copia (o mueve si `move_source == true`) un archivo o carpeta de juego a `data/games/<sistema>/`,
/// o instala automáticamente BIOS (PS2, PS1, GBA, Neo Geo) en su carpeta de sistema.
fn import_single_path(
    dirs: &VaultDirs,
    src: &Path,
    hint: Option<System>,
    move_source: bool,
    sbi_index: &mut Option<Vec<(String, String)>>,
    notices: &mut Vec<String>,
) -> Result<usize, String> {
    let vault_root = &dirs.games;
    if !src.exists() {
        return Err("el archivo ya no existe".into());
    }
    // Si ya vive dentro de la bóveda, no duplicarlo.
    if is_inside(src, vault_root) {
        return Ok(1);
    }

    if src.is_dir() {
        // Parche/actualización de PS4 (`sce_sys/param.sfo` con `CATEGORY == "gp"`).
        let ps4_sfo = src.join("sce_sys").join("param.sfo");
        if ps4_sfo.is_file()
            && titanyx_launcher::detect::sfo_field(&ps4_sfo, "CATEGORY").as_deref() == Some("gp")
        {
            let title_id = titanyx_launcher::detect::sfo_field(&ps4_sfo, "TITLE_ID")
                .unwrap_or_else(|| sanitize_name(&dir_or_stem(src)));
            let dest = vault_root
                .join(System::Ps4.id())
                .join(format!("{title_id}-patch"));
            if dest.exists() {
                let _ = fs::remove_dir_all(&dest);
            }
            copy_dir_all(src, &dest).map_err(|e| e.to_string())?;
            if move_source {
                let _ = fs::remove_dir_all(src);
            }
            notices.push(format!("Parche de PS4 ({title_id}) instalado"));
            return Ok(0);
        }
        if let Some(det) = SystemDetector.classify_dir(src) {
            let folder_name = sanitize_name(&dir_or_stem(src));
            let dest = unique_dest(&vault_root.join(&det.system), &folder_name, true);
            copy_dir_all(src, &dest).map_err(|e| e.to_string())?;
            if move_source {
                let _ = fs::remove_dir_all(src);
            }
            return Ok(1);
        }
        // Carpeta con módulos LLE `.sprx` de PS4 sin juegos dentro.
        let candidates = collect_importable_candidates(src);
        let only_sprx = !candidates.is_empty()
            && candidates.iter().all(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("sprx"))
            });
        if only_sprx {
            let n = titanyx_launcher::ps4::install_sys_modules(
                &dirs.shadps4_dir,
                &[src.to_path_buf()],
            )?;
            if move_source {
                let _ = fs::remove_dir_all(src);
            }
            notices.push(format!("{n} módulos PS4 (.sprx) instalados"));
            return Ok(0);
        }
        return import_directory_copy(dirs, src, hint, sbi_index, notices, |_, _, _| {});
    }

    // 0. Detectar e instalar automáticamente BIOS descargadas o cargadas (PS2, PS1, GBA, Neo Geo).
    if let Some(bios_res) = try_install_bios(src, hint, move_source, dirs) {
        let msg = bios_res?;
        notices.push(msg);
        return Ok(0);
    }

    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    // 1. Archivos comprimidos `.zip` / `.7z`: distinguir romset Arcade frente a ROM comprimida de consola.
    if ext == "zip" || ext == "7z" {
        return import_archive(vault_root, src, &ext, hint, move_source, sbi_index);
    }

    // 2. Fichero `.cue`: copiar el `.cue` junto con todas sus pistas `.bin` en subcarpeta propia.
    if ext == "cue" {
        return import_cue_bundle(vault_root, src, hint, move_source, sbi_index);
    }

    // 3. Si nos pasaron una pista `.bin` que tiene un `.cue` hermano en la misma carpeta, importar el `.cue`.
    if ext == "bin" {
        let sibling_cue = src.with_extension("cue");
        if sibling_cue.is_file() {
            return import_cue_bundle(vault_root, &sibling_cue, hint, move_source, sbi_index);
        }
    }

    // 4. ROM o imagen de disco individual (`.iso`, `.chd`, `.pbp`, `.rvz`, `.wbfs`, `.sfc`, `.gba`, `.nes`, …).
    let sys_id = detect_system_with_hint(src, hint).ok_or_else(|| {
        "formato de juego no reconocido para ninguna consola soportada".to_owned()
    })?;
    let sys_dir = vault_root.join(&sys_id);
    fs::create_dir_all(&sys_dir).map_err(|e| e.to_string())?;

    let raw_fname = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "rom.bin".into());
    let clean_name = sanitize_name(&raw_fname);
    // Si es un `.bin` suelto y ya existe el paquete completo `<nombre>/<nombre>.cue` en la bóveda,
    // no crear una segunda copia huérfana junto a la carpeta del disco.
    if ext == "bin" {
        let stem = sanitize_name(&dir_or_stem(src));
        if existing_cue_bundle_dir(&sys_dir.join(&stem)).is_some() {
            if move_source {
                let _ = fs::remove_file(src);
            }
            return Ok(1);
        }
    }
    // Cargar dos veces el mismo juego no crea «Juego (2).sfc»: si ya está guardado, no se copia.
    if same_size(src, &sys_dir.join(&clean_name)) {
        if move_source {
            let _ = fs::remove_file(src);
        }
        return Ok(1);
    }
    let dest = unique_dest(&sys_dir, &clean_name, false);
    place_file(src, &dest, move_source).map_err(|e| e.to_string())?;
    Ok(1)
}

/// Extensiones de datos de subcanal que acompañan a una imagen de CD.
const DISC_SIDECAR_EXTS: &[&str] = &["sbi", "sub", "lsd"];

/// Ficheros `<nombre>.sbi|.sub|.lsd` junto al `.cue` cuyo nombre coincide con
/// el del `.cue` o con el de alguna de sus pistas.
fn disc_sidecars(cue_path: &Path, tracks: &[PathBuf]) -> Vec<PathBuf> {
    let parent = cue_path.parent().unwrap_or_else(|| Path::new("."));
    let mut stems: Vec<String> = std::iter::once(cue_path)
        .chain(tracks.iter().map(PathBuf::as_path))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .collect();
    stems.dedup();
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            DISC_SIDECAR_EXTS.contains(&ext.as_str()) && stems.contains(&stem)
        })
        .collect()
}

fn import_cue_bundle(
    vault_root: &Path,
    cue_path: &Path,
    hint: Option<System>,
    move_source: bool,
    sbi_index: &mut Option<Vec<(String, String)>>,
) -> Result<usize, String> {
    let cue_text =
        fs::read_to_string(cue_path).map_err(|e| format!("no se pudo leer .cue: {e}"))?;
    let parent = cue_path.parent().unwrap_or_else(|| Path::new("."));
    let tracks = parse_cue_tracks(&cue_text, parent);
    if tracks.is_empty() {
        return Err("el archivo .cue no referencia ninguna pista .bin".into());
    }
    for t in &tracks {
        if !t.is_file() {
            let miss = t
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            return Err(format!("falta la pista \"{miss}\" junto al .cue"));
        }
    }

    let sys_id = SystemDetector
        .classify_file(cue_path)
        .map(|d| d.system)
        .or_else(|| {
            hint.filter(|s| matches!(s, System::Ps1 | System::Ps2))
                .map(|s| s.id().to_owned())
        })
        .unwrap_or_else(|| System::Ps1.id().to_owned());

    let stem = sanitize_name(&dir_or_stem(cue_path));
    let sys_dir = vault_root.join(&sys_id);
    let existing_bundle = sys_dir.join(&stem);
    if existing_cue_bundle_dir(&existing_bundle).is_some() {
        // El juego `.cue` ya existe en la bóveda: no crear `<nombre> (2)`.
        if move_source {
            for track in &tracks {
                let _ = fs::remove_file(track);
            }
            for sidecar in disc_sidecars(cue_path, &tracks) {
                let _ = fs::remove_file(sidecar);
            }
            let _ = fs::remove_file(cue_path);
            let _ = fs::remove_dir(parent);
        }
        return Ok(1);
    }
    let bundle_dir = unique_dest(&sys_dir, &stem, true);
    fs::create_dir_all(&bundle_dir).map_err(|e| e.to_string())?;

    let cue_name = cue_path.file_name().ok_or("nombre .cue inválido")?;
    let dest_cue = bundle_dir.join(cue_name);
    place_file(cue_path, &dest_cue, move_source).map_err(|e| e.to_string())?;
    for track in &tracks {
        if let Some(tname) = track.file_name() {
            let dst = bundle_dir.join(tname);
            if !dst.exists() {
                place_file(track, &dst, move_source).map_err(|e| e.to_string())?;
            }
        }
    }
    // Ficheros auxiliares del disco que el `.cue` no referencia pero el
    // emulador busca por nombre: sin el `.sbi`, los juegos PAL con LibCrypt
    // (p. ej. Crash Team Racing europeo) se cuelgan al empezar a jugar.
    for sidecar in disc_sidecars(cue_path, &tracks) {
        if let Some(name) = sidecar.file_name() {
            let dst = bundle_dir.join(name);
            if !dst.exists() {
                place_file(&sidecar, &dst, move_source).map_err(|e| e.to_string())?;
            }
        }
    }

    // Si es un disco PS1 PAL con protección LibCrypt y venía sin `.sbi`, bajarlo automáticamente.
    if sys_id == System::Ps1.id() {
        ensure_ps1_libcrypt_sbi(&dest_cue, sbi_index);
    }

    // Si estábamos moviendo desde una subcarpeta temporal de descargas y quedó vacía, limpiarla.
    if move_source {
        let _ = fs::remove_dir(parent);
    }
    Ok(1)
}

fn import_archive(
    vault_root: &Path,
    archive_path: &Path,
    ext: &str,
    hint: Option<System>,
    move_source: bool,
    sbi_index: &mut Option<Vec<(String, String)>>,
) -> Result<usize, String> {
    // En Arcade (`hint == Some(System::Arcade)`) o ZIP sin ROMs de consola: conservar el romset intacto
    // y con su nombre exacto (FBNeo identifica cada juego estrictamente por el nombre del `.zip`/`.7z`).
    if hint == Some(System::Arcade)
        || (ext == "zip" && !zip_looks_like_console_rom(archive_path, hint)?)
    {
        let arcade_dir = vault_root.join(System::Arcade.id());
        fs::create_dir_all(&arcade_dir).map_err(|e| e.to_string())?;
        let fname = archive_path
            .file_name()
            .map(|n| sanitize_name(&n.to_string_lossy()))
            .unwrap_or_else(|| format!("arcade.{ext}"));
        let dest = arcade_dir.join(&fname);
        if same_size(archive_path, &dest) {
            if move_source {
                let _ = fs::remove_file(archive_path);
            }
            return Ok(1);
        }
        place_file(archive_path, &dest, move_source).map_err(|e| e.to_string())?;
        return Ok(1);
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let staging_base = vault_root.join(format!(".staging-{}-{stamp}", std::process::id()));
    let hint_sub = match hint {
        Some(sys) => staging_base.join(sys.id()),
        None => staging_base.clone(),
    };
    let stem = sanitize_name(&dir_or_stem(archive_path));
    let extract_dir = hint_sub.join(&stem);
    fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;

    let outcome = (|| -> Result<usize, String> {
        if ext == "zip" {
            let file = File::open(archive_path).map_err(|e| e.to_string())?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;
            zip.extract(&extract_dir)
                .map_err(|e| format!("error extrayendo ZIP: {e}"))?;
        } else {
            sevenz_rust2::decompress_file(archive_path, &extract_dir)
                .map_err(|e| format!("error extrayendo 7z: {e}"))?;
        }

        let detected_games = find_games_in_dir(&extract_dir);
        if detected_games.is_empty() {
            // Si no había ninguna ROM de consola dentro (p. ej. era un romset 7z/zip de Arcade), guardarlo en Arcade.
            let arcade_dir = vault_root.join(System::Arcade.id());
            fs::create_dir_all(&arcade_dir).map_err(|e| e.to_string())?;
            let fname = archive_path
                .file_name()
                .map(|n| sanitize_name(&n.to_string_lossy()))
                .unwrap_or_else(|| format!("{stem}.{ext}"));
            let dest = arcade_dir.join(&fname);
            place_file(archive_path, &dest, move_source).map_err(|e| e.to_string())?;
            return Ok(1);
        }

        // Si todo el archivo comprimido corresponde a un juego multiarchivo (p. ej. `.cue` + `.bin` o PS3/PS4),
        // mover la carpeta limpia entera a `vault_root/<sistema>/<stem>/`.
        let all_files = count_regular_files(&extract_dir);
        if detected_games.len() == 1 && (!detected_games[0].consumes.is_empty() || all_files > 1) {
            let sys_dir = vault_root.join(&detected_games[0].system);
            fs::create_dir_all(&sys_dir).map_err(|e| e.to_string())?;
            let preferred = sys_dir.join(&stem);
            if existing_cue_bundle_dir(&preferred).is_some() {
                if move_source {
                    let _ = fs::remove_file(archive_path);
                }
                return Ok(1);
            }
            let dest_bundle = unique_dest(&sys_dir, &stem, true);
            move_dir(&extract_dir, &dest_bundle).map_err(|e| e.to_string())?;
            if detected_games[0].system == System::Ps1.id() {
                repair_ps1_sbi_in_dir(&dest_bundle, sbi_index);
            }
            if move_source {
                let _ = fs::remove_file(archive_path);
            }
            return Ok(1);
        }

        // Si son ficheros individuales (cartuchos `.sfc`, `.gba`, `.nes`, `.iso`, `.chd`), mover cada uno a su consola.
        let mut count = 0usize;
        for g in detected_games {
            let sys_dir = vault_root.join(&g.system);
            fs::create_dir_all(&sys_dir).map_err(|e| e.to_string())?;
            if !g.consumes.is_empty() {
                let g_stem = sanitize_name(&g.title);
                let bundle = unique_dest(&sys_dir, &g_stem, true);
                fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
                let mut dest_launch = None;
                if let Some(fname) = g.launch_path.file_name() {
                    let dst = bundle.join(fname);
                    place_file(&g.launch_path, &dst, true).map_err(|e| e.to_string())?;
                    dest_launch = Some(dst);
                }
                for c in &g.consumes {
                    if let Some(cf) = c.file_name() {
                        let _ = place_file(c, &bundle.join(cf), true);
                    }
                }
                for sidecar in disc_sidecars(&g.launch_path, &g.consumes) {
                    if let Some(sf) = sidecar.file_name() {
                        let _ = place_file(&sidecar, &bundle.join(sf), true);
                    }
                }
                if g.system == System::Ps1.id()
                    && let Some(ref cue) = dest_launch
                {
                    ensure_ps1_libcrypt_sbi(cue, sbi_index);
                }
            } else if let Some(fname) = g.launch_path.file_name() {
                let dest = unique_dest(&sys_dir, &sanitize_name(&fname.to_string_lossy()), false);
                place_file(&g.launch_path, &dest, true).map_err(|e| e.to_string())?;
            }
            count += 1;
        }

        if move_source {
            let _ = fs::remove_file(archive_path);
        }
        Ok(count)
    })();

    let _ = fs::remove_dir_all(&staging_base);
    outcome
}

fn zip_looks_like_console_rom(archive_path: &Path, hint: Option<System>) -> Result<bool, String> {
    if hint.is_some_and(|s| s != System::Arcade) {
        return Ok(true);
    }
    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP inválido: {e}"))?;
    for i in 0..zip.len() {
        let Ok(entry) = zip.by_index(i) else { continue };
        if entry.is_dir() {
            continue;
        }
        let Ok(name) = entry.name() else { continue };
        let name = name.to_ascii_lowercase();
        if name.ends_with("eboot.bin") || name.ends_with("param.sfo") {
            return Ok(true);
        }
        if let Some((_, ext)) = name.rsplit_once('.') {
            if CONSOLE_EXTS_IN_ARCHIVE.contains(&ext) {
                return Ok(true);
            }
            // Pista `.bin` de CD-ROM (> 16 MiB) frente a chips pequeños de romsets MAME/FBNeo.
            if ext == "bin" && entry.size() > 16 * 1024 * 1024 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn import_directory_copy(
    dirs: &VaultDirs,
    folder: &Path,
    hint: Option<System>,
    sbi_index: &mut Option<Vec<(String, String)>>,
    notices: &mut Vec<String>,
    mut on_progress: impl FnMut(usize, usize, &str),
) -> Result<usize, String> {
    if !folder.is_dir() {
        return Err("la carpeta seleccionada no existe".into());
    }
    if is_inside(folder, &dirs.games) {
        return Ok(0);
    }
    if SystemDetector.classify_dir(folder).is_some() {
        on_progress(1, 1, &dir_or_stem(folder));
        return import_single_path(dirs, folder, hint, false, sbi_index, notices);
    }

    let candidates = collect_importable_candidates(folder);
    if candidates.is_empty() {
        return Err("no se encontraron juegos compatibles en esa carpeta".into());
    }

    let total = candidates.len();
    let mut imported = 0usize;
    for (idx, item) in candidates.iter().enumerate() {
        let label = dir_or_stem(item);
        on_progress(idx + 1, total, &label);
        let item_hint = hint.or_else(|| infer_system_from_ancestors(item));
        if let Ok(n) = import_single_path(dirs, item, item_hint, false, sbi_index, notices) {
            imported += n;
        }
    }
    Ok(imported)
}

fn migrate_legacy_dir(
    dirs: &VaultDirs,
    dir: &Path,
    sbi_index: &mut Option<Vec<(String, String)>>,
    notices: &mut Vec<String>,
) -> Result<usize, String> {
    let candidates = collect_importable_candidates(dir);
    let mut moved = 0usize;
    for item in candidates {
        // Nunca mover archivos que otro proceso (p. ej. el plugin descargando/extrayendo)
        // todavía tiene abiertos en escritura.
        if candidate_is_busy(&item) {
            continue;
        }
        let hint = infer_system_from_ancestors(&item);
        if let Ok(n) = import_single_path(dirs, &item, hint, true, sbi_index, notices) {
            moved += n;
        }
    }
    Ok(moved)
}

fn collect_importable_candidates(root: &Path) -> Vec<PathBuf> {
    let mut consumed: HashSet<PathBuf> = HashSet::new();
    let mut items: Vec<PathBuf> = Vec::new();

    let mut walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .sort_by(|a, b| sort_cue_first(a.path()).cmp(&sort_cue_first(b.path())))
        .into_iter();

    while let Some(Ok(entry)) = walker.next() {
        let path = entry.path();
        if path == root {
            continue;
        }
        if entry.file_type().is_dir() {
            // Saltar carpetas temporales ocultas (`.extracting-*`, `.repack-*`, `.staging-*`).
            if entry.file_name().to_string_lossy().starts_with('.') {
                walker.skip_current_dir();
                continue;
            }
            if SystemDetector.classify_dir(path).is_some() {
                items.push(path.to_path_buf());
                walker.skip_current_dir();
            }
            continue;
        }
        if !entry.file_type().is_file() || consumed.contains(path) {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "part" || ext == "tmp" {
            continue;
        }
        if ext == "cue" {
            if let Ok(text) = fs::read_to_string(path) {
                if let Some(parent) = path.parent() {
                    for t in parse_cue_tracks(&text, parent) {
                        consumed.insert(t);
                    }
                }
            }
            items.push(path.to_path_buf());
            continue;
        }
        if ext == "zip"
            || ext == "7z"
            || matches!(ext.as_str(), "pkg" | "rap" | "pup" | "sprx")
            || SystemDetector.classify_file(path).is_some()
        {
            items.push(path.to_path_buf());
        }
    }
    items
}

fn find_games_in_dir(root: &Path) -> Vec<Detected> {
    let mut consumed: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    let mut walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .sort_by(|a, b| sort_cue_first(a.path()).cmp(&sort_cue_first(b.path())))
        .into_iter();

    while let Some(Ok(entry)) = walker.next() {
        let path = entry.path();
        if entry.file_type().is_dir() {
            if path != root && entry.file_name().to_string_lossy().starts_with('.') {
                walker.skip_current_dir();
                continue;
            }
            if let Some(det) = SystemDetector.classify_dir(path) {
                out.push(det);
                walker.skip_current_dir();
            }
        } else if entry.file_type().is_file() && !consumed.contains(path) {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("7z") {
                continue;
            }
            if let Some(det) = SystemDetector.classify_file(path) {
                consumed.extend(det.consumes.iter().cloned());
                out.push(det);
            }
        }
    }
    out
}

fn detect_system_with_hint(file: &Path, hint: Option<System>) -> Option<String> {
    if let Some(det) = SystemDetector.classify_file(file) {
        return Some(det.system);
    }
    hint.map(|s| s.id().to_owned())
}

fn infer_system_from_ancestors(path: &Path) -> Option<System> {
    for anc in path.ancestors().skip(1) {
        let name = anc.file_name()?.to_string_lossy().to_ascii_lowercase();
        let sys = match name.as_str() {
            "arcade" | "mame" | "fbneo" => Some(System::Arcade),
            "nes" | "famicom" => Some(System::Nes),
            "snes" | "super-nintendo" | "sfc" => Some(System::Snes),
            "gba" | "game-boy-advance" => Some(System::GameBoyAdvance),
            "ps1" | "psx" | "playstation" => Some(System::Ps1),
            "ps2" | "playstation-2" => Some(System::Ps2),
            "ps3" | "playstation-3" => Some(System::Ps3),
            "ps4" | "playstation-4" => Some(System::Ps4),
            "gamecube" | "gc" => Some(System::GameCube),
            "wii" | "nintendo-wii" => Some(System::Wii),
            _ => None,
        };
        if sys.is_some() {
            return sys;
        }
    }
    None
}

/// Elimina los archivos en disco de un juego cuando el usuario lo borra explícitamente desde Titanyx.
#[cfg(test)]
pub fn delete_game_on_disk(vault_root: &Path, entry: &GameEntry) -> Result<(), String> {
    delete_game_on_disk_in(vault_root, None, entry)
}

pub fn delete_game_on_disk_in(
    vault_root: &Path,
    rpcs3_hdd: Option<&Path>,
    entry: &GameEntry,
) -> Result<(), String> {
    let launch = Path::new(&entry.path);
    if let Some(hdd) = rpcs3_hdd
        && launch.exists()
        && is_inside(launch, hdd)
        && let Ok(rel) = launch.strip_prefix(hdd)
        && let Some(title_dir) = rel.components().next()
    {
        let pkg_dir = hdd.join(title_dir);
        if pkg_dir.is_dir() {
            fs::remove_dir_all(&pkg_dir).map_err(|e| e.to_string())?;
        }
    } else if launch.exists() && is_inside(launch, vault_root) {
        // Nunca se borra nada fuera de la bóveda ni de dev_hdd0/game: un juego externo solo sale del catálogo.
        let ext = launch
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        // Caso 1: PS3 (`<juego>/PS3_GAME/USRDIR/EBOOT.BIN`) o PS4 (`<juego>/eboot.bin`) dentro de la bóveda.
        if let Some(bundle_dir) = managed_bundle_subdir(vault_root, launch) {
            // Si vive en una subcarpeta dedicada dentro de `data/games/<sistema>/<juego>/`, borrar la subcarpeta completa.
            fs::remove_dir_all(&bundle_dir).map_err(|e| e.to_string())?;
        } else {
            // Caso 2: `.cue` fuera de subcarpeta dedicada -> borrar pistas `.bin`, sidecars `.sbi` y el `.cue`.
            if ext == "cue"
                && let Ok(text) = fs::read_to_string(launch)
                && let Some(parent) = launch.parent()
            {
                let tracks = parse_cue_tracks(&text, parent);
                for sidecar in disc_sidecars(launch, &tracks) {
                    let _ = fs::remove_file(sidecar);
                }
                for track in tracks {
                    let _ = fs::remove_file(track);
                }
            }
            let _ = fs::remove_file(launch);
        }
    }

    if let Some(ref art) = entry.boxart {
        let _ = fs::remove_file(art);
    }
    Ok(())
}

/// Si `launch` está en `vault_root/<sistema>/<subcarpeta_del_juego>/...`, devuelve `<subcarpeta_del_juego>`.
fn managed_bundle_subdir(vault_root: &Path, launch: &Path) -> Option<PathBuf> {
    let rel = launch.strip_prefix(vault_root).ok()?;
    let mut comps = rel.components();
    let sys_comp = comps.next()?;
    let second_comp = comps.next()?;
    // Si hay un tercer componente, entonces `second_comp` es una subcarpeta dedicada al juego.
    comps.next()?;
    Some(vault_root.join(sys_comp).join(second_comp))
}

fn parse_cue_tracks(cue_text: &str, dir: &Path) -> Vec<PathBuf> {
    cue_text
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("FILE")?.trim();
            let name = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next()?,
                None => rest.split_whitespace().next()?,
            };
            Some(dir.join(name))
        })
        .collect()
}

fn place_file(src: &Path, dst: &Path, move_source: bool) -> io::Result<()> {
    if let Some(p) = dst.parent() {
        fs::create_dir_all(p)?;
    }
    if move_source && fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_streaming(src, dst)?;
    if move_source {
        let _ = fs::remove_file(src);
    }
    Ok(())
}

fn copy_streaming(src: &Path, dst: &Path) -> io::Result<()> {
    let mut reader = File::open(src)?;
    let part = dst.with_extension("titanyx_copying");
    let mut writer = File::create(&part)?;
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
    }
    writer.flush()?;
    drop(writer);
    if dst.exists() {
        let _ = fs::remove_file(dst);
    }
    fs::rename(&part, dst)
}

fn move_dir(src: &Path, dst: &Path) -> io::Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    copy_dir_all(src, dst)?;
    let _ = fs::remove_dir_all(src);
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else if ty.is_file() {
            copy_streaming(&entry.path(), &target)?;
        }
    }
    Ok(())
}

fn count_regular_files(dir: &Path) -> usize {
    walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .count()
}

fn same_size(a: &Path, b: &Path) -> bool {
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(ma), Ok(mb)) => ma.is_file() && mb.is_file() && ma.len() == mb.len(),
        _ => false,
    }
}

/// Comprueba si `dir` ya contiene un disco `.cue` válido con todas sus pistas `.bin` presentes.
fn existing_cue_bundle_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
            && let Ok(text) = fs::read_to_string(&path)
        {
            let tracks = parse_cue_tracks(&text, dir);
            if !tracks.is_empty() && tracks.iter().all(|t| t.is_file()) {
                return Some(path);
            }
        }
    }
    None
}

/// Comprueba si otro proceso mantiene el archivo abierto (p. ej. una descarga o extracción en curso).
fn is_file_busy(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // `share_mode(0)` pide acceso exclusivo sin truncar: falla con ERROR_SHARING_VIOLATION
        // si cualquier otro proceso tiene el archivo abierto.
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(path)
            .is_err()
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

fn candidate_is_busy(path: &Path) -> bool {
    if path.is_dir() {
        return false;
    }
    if is_file_busy(path) {
        return true;
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
        && let Ok(text) = fs::read_to_string(path)
        && let Some(parent) = path.parent()
    {
        return parse_cue_tracks(&text, parent)
            .iter()
            .any(|t| t.is_file() && is_file_busy(t));
    }
    false
}

/// Elimina pistas `.bin` huérfanas sueltas en `data/games/<ps1|ps2>/<nombre>.bin` cuando ya
/// existe el paquete completo `data/games/<ps1|ps2>/<nombre>/<nombre>.cue` (con todas sus pistas)
/// y el `.bin` huérfano no está siendo usado por ningún proceso.
pub fn cleanup_orphan_bin_duplicates(vault_root: &Path) -> usize {
    let mut removed = 0usize;
    for sys in [System::Ps1.id(), System::Ps2.id()] {
        let sys_dir = vault_root.join(sys);
        let Ok(entries) = fs::read_dir(&sys_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
            {
                continue;
            }
            let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            let bundle_dir = sys_dir.join(&stem);
            let Some(cue) = existing_cue_bundle_dir(&bundle_dir) else {
                continue;
            };
            let Ok(cue_text) = fs::read_to_string(&cue) else {
                continue;
            };
            let tracks = parse_cue_tracks(&cue_text, &bundle_dir);
            let orphan_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let max_track = tracks
                .iter()
                .filter_map(|t| fs::metadata(t).ok().map(|m| m.len()))
                .max()
                .unwrap_or(0);
            if orphan_size <= max_track && !is_file_busy(&path) && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

fn is_inside(path: &Path, root: &Path) -> bool {
    match (fs::canonicalize(path), fs::canonicalize(root)) {
        (Ok(p), Ok(r)) => p.starts_with(&r),
        _ => path.starts_with(root),
    }
}

fn unique_dest(parent: &Path, name: &str, is_dir: bool) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = if is_dir {
        name.to_owned()
    } else {
        p.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_owned())
    };
    let ext = if is_dir {
        None
    } else {
        p.extension().map(|e| e.to_string_lossy().into_owned())
    };
    for i in 2..1000 {
        let candidate = match &ext {
            Some(e) => parent.join(format!("{stem} ({i}).{e}")),
            None => parent.join(format!("{stem} ({i})")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    first
}

fn dir_or_stem(path: &Path) -> String {
    if path.is_dir() {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "juego".into())
    } else {
        path.file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "juego".into())
    }
}

fn sanitize_name(raw: &str) -> String {
    let mut s: String = raw
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim().trim_start_matches('.').to_owned();
    if s.is_empty() { "juego".into() } else { s }
}

fn sort_cue_first(path: &Path) -> (bool, std::ffi::OsString) {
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

// --- Detección e instalación automática de BIOS (PS2 / PS1 / GBA / Neo Geo) ---

fn find_rpcs3_exe(rpcs3_dir: &Path) -> Option<PathBuf> {
    let direct = rpcs3_dir.join("rpcs3.exe");
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(rpcs3_dir).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join("rpcs3.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn try_install_bios(
    src: &Path,
    hint: Option<System>,
    move_source: bool,
    dirs: &VaultDirs,
) -> Option<Result<String, String>> {
    let fname = src.file_name()?.to_string_lossy().to_ascii_lowercase();
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let size = fs::metadata(src).ok()?.len();

    // 1. BIOS de Arcade (`neogeo`, `pgm`, `qsound`, `naomi`, `stvbios`, …) -> FBNeo, MAME y Arcade.
    if (ext == "zip" || ext == "7z") && titanyx_launcher::detect::is_arcade_bios_stem(&stem) {
        let res = (|| -> Result<String, String> {
            let zip_name = format!("{stem}.zip");
            let fbneo_dir = dirs.system.join("fbneo");
            let mame_dir = dirs.system.join("mame");
            let arcade_dir = dirs.games.join(System::Arcade.id());
            fs::create_dir_all(&fbneo_dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&mame_dir).map_err(|e| e.to_string())?;
            fs::create_dir_all(&arcade_dir).map_err(|e| e.to_string())?;

            let target_fbneo = fbneo_dir.join(&zip_name);
            let target_mame = mame_dir.join(&zip_name);
            let target_sys = dirs.system.join(&zip_name);
            let target_arcade = arcade_dir.join(&zip_name);
            if ext == "zip" {
                copy_streaming(src, &target_fbneo).map_err(|e| e.to_string())?;
                copy_streaming(src, &target_mame).map_err(|e| e.to_string())?;
                copy_streaming(src, &target_sys).map_err(|e| e.to_string())?;
                copy_streaming(src, &target_arcade).map_err(|e| e.to_string())?;
            } else {
                // Reempaquetar `.7z` a `.zip` sin compresión extra para máxima compatibilidad en FBNeo y MAME.
                repack_7z_to_stored_zip(src, &target_fbneo)?;
                copy_streaming(&target_fbneo, &target_mame).map_err(|e| e.to_string())?;
                copy_streaming(&target_fbneo, &target_sys).map_err(|e| e.to_string())?;
                copy_streaming(&target_fbneo, &target_arcade).map_err(|e| e.to_string())?;
            }
            if move_source {
                let _ = fs::remove_file(src);
            }
            Ok(format!(
                "BIOS de Arcade ({zip_name}) instalada para FBNeo y MAME"
            ))
        })();
        return Some(res);
    }

    // 1b. Licencias `.rap` de PS3 -> `rpcs3/dev_hdd0/home/00000001/exdata/`.
    if ext == "rap" {
        let res = titanyx_launcher::ps3::install_rap(&dirs.rpcs3_dir, src).map(|name| {
            if move_source {
                let _ = fs::remove_file(src);
            }
            format!("Licencia PS3 ({name}) instalada")
        });
        return Some(res);
    }

    // 1c. Firmware oficial `.pup` de PS3 (`PS3UPDAT.PUP`).
    if ext == "pup" {
        let res = (|| -> Result<String, String> {
            titanyx_launcher::ps3::install_firmware_file(&dirs.emulators, src)?;
            if move_source {
                let _ = fs::remove_file(src);
            }
            Ok("Firmware de PS3 listo: se instalará al abrir el primer juego".to_owned())
        })();
        return Some(res);
    }

    // 1d. Paquetes `.pkg`: distinguir PS4 (`\x7FCNT`) frente a PS3 (`\x7FPKG`).
    if ext == "pkg" {
        let res = (|| -> Result<String, String> {
            let mut magic = [0u8; 4];
            let mut f =
                File::open(src).map_err(|e| format!("no se pudo leer el paquete .pkg: {e}"))?;
            f.read_exact(&mut magic)
                .map_err(|_| "archivo .pkg inválido o demasiado pequeño".to_owned())?;
            drop(f);
            if &magic == b"\x7FCNT" {
                return Err("los .pkg de PS4 cifrados no se pueden instalar directamente; carga la carpeta ya extraída del juego de PS4 (eboot.bin + sce_sys/param.sfo).".to_owned());
            }
            if &magic != b"\x7FPKG" {
                return Err(
                    "archivo .pkg no reconocido (solo se admiten paquetes PS3 válidos)".to_owned(),
                );
            }
            let exe = find_rpcs3_exe(&dirs.rpcs3_dir).ok_or_else(|| {
                "Falta el instalador de paquetes de PS3: usa «+ PKG / RAP» en Ajustes → Sistema para descargarlo".to_owned()
            })?;
            titanyx_launcher::ps3::install_pkg(&exe, src)?;
            if move_source {
                let _ = fs::remove_file(src);
            }
            Ok("Paquete PS3 (.pkg) instalado en la biblioteca".to_owned())
        })();
        return Some(res);
    }

    // 1e. Módulos LLE `.sprx` de PS4 -> `shadPS4/sys_modules/`.
    if ext == "sprx" {
        let res =
            titanyx_launcher::ps4::install_sys_modules(&dirs.shadps4_dir, &[src.to_path_buf()])
                .map(|n| {
                    if move_source {
                        let _ = fs::remove_file(src);
                    }
                    format!("{n} módulo PS4 (.sprx) instalado")
                });
        return Some(res);
    }

    // 2. BIOS de PS2: archivo suelto de 4-8 MB (que no sea imagen de disco) o paquete `.zip`/`.7z` de BIOS PS2.
    let is_ps2_bios_name = (fname.contains("ps2") || fname.contains("pcsx2"))
        && (fname.contains("bios") || fname.contains("scph"));
    let is_ps2_bios_raw = titanyx_launcher::ps2::is_bios_candidate(src)
        && matches!(ext.as_str(), "bin" | "rom" | "rom0")
        && SystemDetector.classify_file(src).is_none();
    let is_ps2_bios_archive = (ext == "zip" || ext == "7z")
        && (is_ps2_bios_name || (hint == Some(System::Ps2) && fname.contains("bios")));
    if is_ps2_bios_raw || is_ps2_bios_archive {
        let res = titanyx_launcher::ps2::install_bios(
            src,
            &titanyx_launcher::ps2::bios_dir(&dirs.emulators),
        )
        .map(|name| {
            if move_source {
                let _ = fs::remove_file(src);
            }
            format!("BIOS de PS2 ({name}) instalada y lista para jugar")
        })
        .map_err(|e| e.to_string());
        return Some(res);
    }

    // 3. BIOS de PS1 (512 KiB exactos: `scph1001.bin`, `scph5501.bin`, `scph7502.bin`, etc., o paquete `.zip`/`.7z`).
    let is_ps1_bios_raw =
        ext == "bin" && size == 524_288 && (fname.starts_with("scph") || fname.contains("psx"));
    let is_ps1_bios_archive = (ext == "zip" || ext == "7z")
        && ((fname.contains("psx") || fname.contains("ps1")) && fname.contains("bios"));
    if is_ps1_bios_raw || is_ps1_bios_archive {
        let res = install_system_bios_files(src, &ext, &dirs.system, 524_288, None, move_source)
            .map(|_| "BIOS de PS1 instalada en Titanyx".to_owned());
        return Some(res);
    }

    // 4. BIOS de GBA (`gba_bios.bin`, 16 KiB exactos, o paquete `.zip`/`.7z`).
    let is_gba_bios_raw = ext == "bin" && size == 16_384 && fname.contains("gba");
    let is_gba_bios_archive =
        (ext == "zip" || ext == "7z") && fname.contains("gba") && fname.contains("bios");
    if is_gba_bios_raw || is_gba_bios_archive {
        let res = install_system_bios_files(
            src,
            &ext,
            &dirs.system,
            16_384,
            Some("gba_bios.bin"),
            move_source,
        )
        .map(|_| "BIOS de GBA instalada en Titanyx".to_owned());
        return Some(res);
    }

    None
}

fn install_system_bios_files(
    src: &Path,
    ext: &str,
    system_dir: &Path,
    expected_size: u64,
    fixed_name: Option<&str>,
    move_source: bool,
) -> Result<usize, String> {
    fs::create_dir_all(system_dir).map_err(|e| e.to_string())?;
    if ext != "zip" && ext != "7z" {
        let target_name = fixed_name
            .map(ToOwned::to_owned)
            .or_else(|| src.file_name().map(|n| n.to_string_lossy().into_owned()))
            .ok_or("nombre de BIOS inválido")?;
        copy_streaming(src, &system_dir.join(target_name)).map_err(|e| e.to_string())?;
        if move_source {
            let _ = fs::remove_file(src);
        }
        return Ok(1);
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage =
        std::env::temp_dir().join(format!("titanyx-sysbios-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let outcome = (|| -> Result<usize, String> {
        if ext == "zip" {
            let file = File::open(src).map_err(|e| e.to_string())?;
            let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            zip.extract(&stage).map_err(|e| e.to_string())?;
        } else {
            sevenz_rust2::decompress_file(src, &stage).map_err(|e| e.to_string())?;
        }
        let mut count = 0usize;
        for entry in walkdir::WalkDir::new(&stage).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if fs::metadata(p).is_ok_and(|m| m.len() == expected_size) {
                let target_name = fixed_name
                    .map(ToOwned::to_owned)
                    .or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "bios.bin".into());
                copy_streaming(p, &system_dir.join(target_name)).map_err(|e| e.to_string())?;
                count += 1;
            }
        }
        if count == 0 {
            return Err("el paquete no contenía el archivo de BIOS esperado".into());
        }
        if move_source {
            let _ = fs::remove_file(src);
        }
        Ok(count)
    })();
    let _ = fs::remove_dir_all(&stage);
    outcome
}

fn repack_7z_to_stored_zip(archive_7z: &Path, dst_zip: &Path) -> Result<(), String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage = std::env::temp_dir().join(format!("titanyx-neo7z-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let tmp_zip = dst_zip.with_extension("zip.tmp");
    let res = (|| -> Result<(), String> {
        sevenz_rust2::decompress_file(archive_7z, &stage).map_err(|e| e.to_string())?;
        let out = File::create(&tmp_zip).map_err(|e| e.to_string())?;
        let mut writer = zip::ZipWriter::new(out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for entry in walkdir::WalkDir::new(&stage).into_iter().flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let rel = p
                .strip_prefix(&stage)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            writer.start_file(rel, opts).map_err(|e| e.to_string())?;
            let mut f = File::open(p).map_err(|e| e.to_string())?;
            io::copy(&mut f, &mut writer).map_err(|e| e.to_string())?;
        }
        writer.finish().map_err(|e| e.to_string())?;
        if dst_zip.exists() {
            let _ = fs::remove_file(dst_zip);
        }
        fs::rename(&tmp_zip, dst_zip).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(&stage);
    if res.is_err() {
        let _ = fs::remove_file(&tmp_zip);
    }
    res
}

// --- Protección PS1 LibCrypt (.sbi) --------------------------------------------

const PSX_SBI_INDEX_URL: &str = "https://psxdatacenter.com/sbifiles.html";
const PSX_SBI_BASE_URL: &str = "https://psxdatacenter.com/";

fn repair_ps1_sbi_in_dir(dir: &Path, sbi_index: &mut Option<Vec<(String, String)>>) -> usize {
    let mut fixed = 0usize;
    for entry in walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        let path = entry.path();
        if entry.file_type().is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cue"))
            && ensure_ps1_libcrypt_sbi(path, sbi_index)
        {
            fixed += 1;
        }
    }
    fixed
}

/// Si un disco PS1 PAL (SCES-/SLES-) tiene protección LibCrypt y le falta su `.sbi`,
/// obtiene automáticamente el subcanal correspondiente desde PSX DataCenter y lo coloca
/// con el mismo nombre exacto que el `.cue` para que `pcsx_rearmed` no se congele al jugar.
fn ensure_ps1_libcrypt_sbi(cue_path: &Path, sbi_index: &mut Option<Vec<(String, String)>>) -> bool {
    if !cue_path.is_file() {
        return false;
    }
    let sbi_dest = cue_path.with_extension("sbi");
    if sbi_dest.is_file() || cue_path.with_extension("sub").is_file() {
        return false;
    }
    let Some(serial) = titanyx_launcher::detect::ps1_disc_serial(cue_path) else {
        return false;
    };
    // LibCrypt solo existe en lanzamientos PAL europeos (SCES / SLES).
    if !serial.starts_with("SCES-") && !serial.starts_with("SLES-") {
        return false;
    }

    if sbi_index.is_none() {
        match fetch_bytes_blocking(PSX_SBI_INDEX_URL) {
            Ok(bytes) => {
                let html = String::from_utf8_lossy(&bytes);
                let parsed = parse_psxdatacenter_sbi_index(&html);
                if !parsed.is_empty() {
                    *sbi_index = Some(parsed);
                }
            }
            Err(error) => {
                tracing::debug!(%error, "sin acceso al índice de archivos .sbi LibCrypt");
                return false;
            }
        }
    }

    let Some(index) = sbi_index.as_deref() else {
        return false;
    };
    let cue_stem = cue_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some(rel_href) = pick_sbi_href(index, &serial, &cue_stem) else {
        return false;
    };

    let url = format!("{PSX_SBI_BASE_URL}{}", percent_encode_href_path(rel_href));
    let Ok(archive_bytes) = fetch_bytes_blocking(&url) else {
        tracing::warn!(%serial, %url, "no se pudo descargar el archivo .sbi LibCrypt");
        return false;
    };

    match extract_sbi_from_7z(&archive_bytes, &sbi_dest) {
        Ok(()) => {
            tracing::info!(%serial, dest = %sbi_dest.display(), "subcanal .sbi LibCrypt instalado automáticamente");
            true
        }
        Err(error) => {
            tracing::warn!(%serial, %error, "no se pudo extraer el archivo .sbi LibCrypt");
            false
        }
    }
}

fn fetch_bytes_blocking(url: &str) -> Result<Vec<u8>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let client = reqwest::Client::builder()
            .user_agent("Titanyx/0.1 (+https://github.com/titanyx)")
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| e.to_string())
    })
}

fn parse_psxdatacenter_sbi_index(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("href=\"") {
        let start = pos + rel + 6;
        let Some(end_rel) = html[start..].find('"') else {
            break;
        };
        let href = html[start..start + end_rel].trim();
        pos = start + end_rel + 1;
        if !href.to_ascii_lowercase().ends_with(".7z") {
            continue;
        }
        if let Some(serial) = extract_bracketed_serial(href) {
            out.push((serial, href.trim_start_matches('/').to_owned()));
        }
    }
    out
}

fn extract_bracketed_serial(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once('[') {
        let Some((inside, after_close)) = after_open.split_once(']') else {
            break;
        };
        let cand = inside.trim().to_ascii_uppercase();
        let bytes = cand.as_bytes();
        if bytes.len() == 10
            && bytes[..4].iter().all(u8::is_ascii_alphabetic)
            && bytes[4] == b'-'
            && bytes[5..].iter().all(u8::is_ascii_digit)
        {
            return Some(cand);
        }
        rest = after_close;
    }
    None
}

fn pick_sbi_href<'a>(
    index: &'a [(String, String)],
    serial: &str,
    cue_stem: &str,
) -> Option<&'a str> {
    let matches: Vec<&str> = index
        .iter()
        .filter(|(s, _)| s.eq_ignore_ascii_case(serial))
        .map(|(_, href)| href.as_str())
        .collect();
    if matches.is_empty() {
        return None;
    }
    if matches.len() == 1 {
        return Some(matches[0]);
    }
    let stem_l = cue_stem.to_ascii_lowercase();
    let wants_no_edc = stem_l.contains("no edc") || stem_l.contains("no-edc");
    if wants_no_edc {
        if let Some(m) = matches
            .iter()
            .find(|h| h.to_ascii_lowercase().contains("no edc"))
        {
            return Some(*m);
        }
    } else if let Some(m) = matches.iter().find(|h| {
        let hl = h.to_ascii_lowercase();
        hl.contains("(edc)") && !hl.contains("no edc")
    }) {
        return Some(*m);
    }
    Some(matches[0])
}

fn percent_encode_href_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 16);
    for b in path.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'/' | b'-' | b'_' | b'.' | b'(' | b')' | b'&' | b'+' | b'\''
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn extract_sbi_from_7z(archive_bytes: &[u8], dest_sbi: &Path) -> Result<(), String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work = std::env::temp_dir().join(format!("titanyx-sbi-{}-{stamp}", std::process::id()));
    let archive_file = work.join("subchannel.7z");
    let extract_dir = work.join("out");
    fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;

    let res = (|| -> Result<(), String> {
        fs::write(&archive_file, archive_bytes).map_err(|e| e.to_string())?;
        sevenz_rust2::decompress_file(&archive_file, &extract_dir).map_err(|e| e.to_string())?;
        let sbi_src = walkdir::WalkDir::new(&extract_dir)
            .into_iter()
            .flatten()
            .map(|e| e.into_path())
            .find(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("sbi"))
            })
            .ok_or_else(|| "el paquete .7z no contenía ningún archivo .sbi".to_owned())?;
        let data = fs::read(&sbi_src).map_err(|e| e.to_string())?;
        if data.len() < 4 || &data[..4] != b"SBI\0" {
            return Err("el archivo .sbi extraído no tiene cabecera válida".into());
        }
        let tmp_dest = dest_sbi.with_extension("sbi.tmp");
        fs::write(&tmp_dest, &data).map_err(|e| e.to_string())?;
        if dest_sbi.exists() {
            let _ = fs::remove_file(dest_sbi);
        }
        fs::rename(&tmp_dest, dest_sbi).map_err(|e| e.to_string())
    })();

    let _ = fs::remove_dir_all(&work);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cue_import_keeps_libcrypt_subchannel_files() {
        let tmp = std::env::temp_dir().join(format!("titanyx-vault-sbi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let source = tmp.join("origen");
        let vault = tmp.join("vault");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&vault).unwrap();
        fs::write(
            source.join("Juego (Europe).cue"),
            "FILE \"Juego (Europe).bin\" BINARY\n  TRACK 01 MODE2/2352\n",
        )
        .unwrap();
        fs::write(source.join("Juego (Europe).bin"), vec![0u8; 4096]).unwrap();
        fs::write(source.join("Juego (Europe).sbi"), b"SBI\0").unwrap();
        fs::write(source.join("Otro juego.sbi"), b"SBI\0").unwrap();

        let mut sbi_idx = Some(Vec::new());
        let mut notices = Vec::new();
        let dirs = VaultDirs {
            games: vault.clone(),
            system: tmp.join("system"),
            emulators: tmp.join("emulators"),
            rpcs3_dir: tmp.join("rpcs3"),
            shadps4_dir: tmp.join("shadPS4"),
        };
        import_single_path(
            &dirs,
            &source.join("Juego (Europe).cue"),
            Some(System::Ps1),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap();
        let bundle = fs::read_dir(vault.join("ps1"))
            .unwrap()
            .flatten()
            .next()
            .unwrap()
            .path();
        assert!(
            bundle.join("Juego (Europe).sbi").exists(),
            "el .sbi viaja con su disco"
        );
        assert!(
            !bundle.join("Otro juego.sbi").exists(),
            "no se copian ficheros de otros juegos"
        );
        assert!(
            source.join("Juego (Europe).sbi").exists(),
            "el original no se toca"
        );
        fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn parses_psxdatacenter_sbi_index_and_picks_edc_variant() {
        let html = r#"
            <a href="sbifiles/Crash Bash (E)(F)(G)(I)(S) [SCES-02834] sbi.7z">Crash Bash</a>
            <a href="sbifiles/CTR - Crash Team Racing (E)(F)(G)(I)(S) (EDC) [SCES-02105] sbi.7z">CTR EDC</a>
            <a href="sbifiles/CTR - Crash Team Racing (E)(F)(G)(I)(S) (No EDC) [SCES-02105] sbi.7z">CTR No EDC</a>
        "#;
        let idx = parse_psxdatacenter_sbi_index(html);
        assert_eq!(idx.len(), 3);
        let edc =
            pick_sbi_href(&idx, "SCES-02105", "CTR - Crash Team Racing (Europe) (EDC)").unwrap();
        assert!(edc.contains("(EDC)"));
        let no_edc = pick_sbi_href(
            &idx,
            "SCES-02105",
            "CTR - Crash Team Racing (Europe) (No EDC)",
        )
        .unwrap();
        assert!(no_edc.contains("(No EDC)"));
        let encoded = percent_encode_href_path(edc);
        assert!(encoded.contains("%5BSCES-02105%5D"));
        assert!(!encoded.contains(' '));
    }

    #[test]
    fn copies_rom_without_removing_original_and_deletes_only_vault_copy() {
        let tmp = std::env::temp_dir().join(format!("titanyx-vault-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let downloads = tmp.join("Downloads");
        let vault = tmp.join("vault");
        fs::create_dir_all(&downloads).unwrap();
        fs::create_dir_all(&vault).unwrap();

        let src_rom = downloads.join("Super Mario World.sfc");
        fs::write(&src_rom, vec![0xAA; 1024]).unwrap();

        let mut sbi_idx = Some(Vec::new());
        let mut notices = Vec::new();
        let dirs = VaultDirs {
            games: vault.clone(),
            system: tmp.join("system"),
            emulators: tmp.join("emulators"),
            rpcs3_dir: tmp.join("rpcs3"),
            shadps4_dir: tmp.join("shadPS4"),
        };
        let n =
            import_single_path(&dirs, &src_rom, None, false, &mut sbi_idx, &mut notices).unwrap();
        assert_eq!(n, 1);
        let vault_copy = vault.join("snes").join("Super Mario World.sfc");
        assert!(vault_copy.exists(), "el juego se copió a la bóveda interna");

        // Simular que el usuario borra el archivo de su carpeta Downloads: la bóveda sigue intacta.
        fs::remove_file(&src_rom).unwrap();
        assert!(
            vault_copy.exists(),
            "borrar de Downloads no borra el juego en Titanyx"
        );

        // Borrar explícitamente desde Titanyx sí elimina la copia de la bóveda.
        let entry = GameEntry {
            id: 1,
            system: "snes".into(),
            path: vault_copy.to_string_lossy().into_owned(),
            title: "Super Mario World".into(),
            size: 1024,
            crc32: None,
            boxart: None,
            serial: None,
            preferred_core: None,
        };
        delete_game_on_disk(&vault, &entry).unwrap();
        assert!(
            !vault_copy.exists(),
            "eliminar desde Titanyx borra el juego"
        );

        // Cargar el mismo juego dos veces no duplica la copia.
        fs::write(&src_rom, vec![0xAA; 1024]).unwrap();
        import_single_path(&dirs, &src_rom, None, false, &mut sbi_idx, &mut notices).unwrap();
        import_single_path(&dirs, &src_rom, None, false, &mut sbi_idx, &mut notices).unwrap();
        let copies = fs::read_dir(vault.join("snes")).unwrap().count();
        assert_eq!(copies, 1, "reimportar no crea «(2)»");

        // Un juego que vive fuera de la bóveda nunca se borra del disco.
        let outside = GameEntry {
            path: src_rom.to_string_lossy().into_owned(),
            ..entry
        };
        delete_game_on_disk(&vault, &outside).unwrap();
        assert!(src_rom.exists(), "no se tocan archivos fuera de Titanyx");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skips_hidden_extracting_dirs_dedups_cue_bundles_and_cleans_orphan_bins() {
        let tmp = std::env::temp_dir().join(format!("titanyx-vault-dedup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let downloads = tmp.join("downloads");
        let vault = tmp.join("vault");
        let hidden = downloads.join("ps1").join(".extracting-123-CTR");
        let source = downloads.join("ps1").join("CTR (USA)");
        fs::create_dir_all(&hidden).unwrap();
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&vault).unwrap();

        // Carpeta temporal `.extracting-*` debe ignorarse por completo.
        fs::write(hidden.join("CTR (USA).bin"), vec![0u8; 4096]).unwrap();
        fs::write(
            source.join("CTR (USA).cue"),
            "FILE \"CTR (USA).bin\" BINARY\n  TRACK 01 MODE2/2352\n",
        )
        .unwrap();
        fs::write(source.join("CTR (USA).bin"), vec![0u8; 8192]).unwrap();

        let candidates = collect_importable_candidates(&downloads);
        assert_eq!(
            candidates.len(),
            1,
            "solo debe ver el .cue visible, nunca .extracting-*"
        );
        assert!(candidates[0].ends_with("CTR (USA).cue"));

        let mut sbi_idx = Some(Vec::new());
        let mut notices = Vec::new();
        let dirs = VaultDirs {
            games: vault.clone(),
            system: tmp.join("system"),
            emulators: tmp.join("emulators"),
            rpcs3_dir: tmp.join("rpcs3"),
            shadps4_dir: tmp.join("shadPS4"),
        };
        import_single_path(
            &dirs,
            &source.join("CTR (USA).cue"),
            Some(System::Ps1),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap();
        // Reimportar el mismo `.cue` no debe crear `CTR (USA) (2)`.
        import_single_path(
            &dirs,
            &source.join("CTR (USA).cue"),
            Some(System::Ps1),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap();
        let ps1_entries: Vec<_> = fs::read_dir(vault.join("ps1")).unwrap().flatten().collect();
        assert_eq!(ps1_entries.len(), 1, "no debe crear carpeta duplicada (2)");

        // Un `.bin` huérfano suelto junto a la carpeta completa `CTR (USA)/` se limpia automáticamente.
        let orphan = vault.join("ps1").join("CTR (USA).bin");
        fs::write(&orphan, vec![0u8; 2048]).unwrap();
        assert_eq!(cleanup_orphan_bin_duplicates(&vault), 1);
        assert!(!orphan.exists());
        assert!(
            vault
                .join("ps1")
                .join("CTR (USA)")
                .join("CTR (USA).cue")
                .exists()
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn installs_arcade_bios_archives_to_fbneo_mame_and_arcade() {
        let tmp =
            std::env::temp_dir().join(format!("titanyx-vault-arcadebios-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let src_zip = tmp.join("pgm.zip");
        {
            let f = File::create(&src_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("pgm_t01s.rom", opts).unwrap();
            zw.write_all(b"PGM_BIOS").unwrap();
            zw.finish().unwrap();
        }
        let dirs = VaultDirs {
            games: tmp.join("vault"),
            system: tmp.join("system"),
            emulators: tmp.join("emulators"),
            rpcs3_dir: tmp.join("rpcs3"),
            shadps4_dir: tmp.join("shadPS4"),
        };
        let mut sbi_idx = Some(Vec::new());
        let mut notices = Vec::new();
        let imported = import_single_path(
            &dirs,
            &src_zip,
            Some(System::Arcade),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap();
        assert_eq!(imported, 0);
        assert!(dirs.system.join("fbneo").join("pgm.zip").is_file());
        assert!(dirs.system.join("mame").join("pgm.zip").is_file());
        assert!(dirs.games.join("arcade").join("pgm.zip").is_file());
        assert!(!notices.is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rejects_encrypted_ps4_pkg_and_installs_ps3_rap() {
        let tmp = std::env::temp_dir().join(format!("titanyx-vault-ps34-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let dirs = VaultDirs {
            games: tmp.join("vault"),
            system: tmp.join("system"),
            emulators: tmp.join("emulators"),
            rpcs3_dir: tmp.join("rpcs3"),
            shadps4_dir: tmp.join("shadPS4"),
        };
        let mut sbi_idx = Some(Vec::new());
        let mut notices = Vec::new();

        // `.pkg` cifrado de PS4 (`\x7FCNT`) debe rechazarse con mensaje claro.
        let ps4_pkg = tmp.join("game.pkg");
        fs::write(&ps4_pkg, b"\x7FCNT00000000").unwrap();
        let err = import_single_path(
            &dirs,
            &ps4_pkg,
            Some(System::Ps4),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap_err();
        assert!(err.contains(".pkg de PS4"), "mensaje obtenido: {err}");

        // `.rap` de 16 bytes debe copiarse en exdata de RPCS3.
        let rap = tmp.join("EP0001-BLES00001_00-TESTLIC000000000.rap");
        fs::write(&rap, [0x11u8; 16]).unwrap();
        let n = import_single_path(
            &dirs,
            &rap,
            Some(System::Ps3),
            false,
            &mut sbi_idx,
            &mut notices,
        )
        .unwrap();
        assert_eq!(n, 0);
        assert!(
            titanyx_launcher::ps3::exdata_dir(&dirs.rpcs3_dir)
                .join("EP0001-BLES00001_00-TESTLIC000000000.rap")
                .is_file()
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
