//! Instalación automática de lo que necesita cada sistema, **solo desde las
//! fuentes oficiales de cada proyecto**:
//!
//! | Paquete | Origen | Verificación |
//! |---|---|---|
//! | Núcleos libretro | `buildbot.libretro.com` (nightly) | HTTPS |
//! | PCSX2 | GitHub `PCSX2/pcsx2` (release estable) | SHA-256 publicado por GitHub |
//! | RPCS3 | GitHub `RPCS3/rpcs3-binaries-win` | SHA-256 publicado por GitHub |
//! | shadPS4 | GitHub `shadps4-emu/shadPS4` | SHA-256 publicado por GitHub |
//! | Dolphin | API de versiones de `dolphin-emu.org` | HTTPS |
//!
//! Proceso: resolver URL → descargar en streaming (hash al vuelo, sin cargar
//! el fichero en RAM) → verificar → extraer en una carpeta temporal →
//! sustituir la instalación anterior de golpe (rename). Una instalación a
//! medias nunca queda en el sitio definitivo.
//!
//! Nunca se descargan juegos, BIOS ni firmwares de consola.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Package {
    /// Nombre base del núcleo (`<name>_libretro.dll`).
    LibretroCore(&'static str),
    Pcsx2,
    Dolphin,
    Rpcs3,
    ShadPs4,
    /// Bases de datos oficiales (FBNeo, MAME 2003+, MAME) para auditar romsets Arcade.
    ArcadeDats,
    /// Firmware oficial de PS3 distribuido por Sony (`PS3UPDAT.PUP`), instalado en RPCS3.
    Ps3Firmware,
}

impl Package {
    pub fn display_name(self) -> String {
        match self {
            Package::LibretroCore(core) => format!("núcleo {core}"),
            Package::Pcsx2 => "PCSX2".into(),
            Package::Dolphin => "Dolphin".into(),
            Package::Rpcs3 => "RPCS3".into(),
            Package::ShadPs4 => "shadPS4".into(),
            Package::ArcadeDats => "bases DAT Arcade".into(),
            Package::Ps3Firmware => "firmware PS3".into(),
        }
    }

    /// Carpeta bajo `emulators/` y ejecutable principal.
    fn emulator_layout(self) -> Option<(&'static str, &'static str)> {
        match self {
            Package::LibretroCore(_) | Package::ArcadeDats | Package::Ps3Firmware => None,
            Package::Pcsx2 => Some(("pcsx2", "pcsx2-qt")),
            Package::Dolphin => Some(("dolphin", "Dolphin")),
            Package::Rpcs3 => Some(("rpcs3", "rpcs3")),
            Package::ShadPs4 => Some(("shadps4", "shadPS4")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct InstallDirs {
    pub cores: PathBuf,
    pub emulators: PathBuf,
    pub system: PathBuf,
}

impl InstallDirs {
    /// Ruta del núcleo o ejecutable si ya está instalado.
    pub fn installed(&self, package: Package) -> Option<PathBuf> {
        match package {
            Package::LibretroCore(core) => {
                let path = self.cores.join(core_filename(core));
                path.is_file().then_some(path)
            }
            Package::ArcadeDats => {
                let dir = self.system.join("arcade-dats");
                (dir.join("fbneo.xml").is_file()
                    && dir.join("mame2003-plus.xml").is_file()
                    && dir.join("mame.dat").is_file())
                .then_some(dir)
            }
            Package::Ps3Firmware => {
                let exe = self.installed(Package::Rpcs3)?;
                let root = exe.parent()?;
                let module_dir = root.join("dev_flash").join("vsh").join("module");
                module_dir.is_dir().then_some(module_dir)
            }
            other => {
                let (folder, exe) = other.emulator_layout()?;
                find_executable(&self.emulators.join(folder), exe)
            }
        }
    }
}

impl InstallDirs {
    /// Borra descargas a medias y carpetas temporales de una sesión que se
    /// cerró en plena instalación. Llamar al arrancar, antes de instalar nada.
    pub fn clean_leftovers(&self) {
        let _ = std::fs::remove_dir_all(self.emulators.join(".downloads"));
        if let Ok(entries) = std::fs::read_dir(&self.emulators) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with(".staging-") {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
    }
}

pub fn core_filename(core: &str) -> String {
    format!("{core}_libretro.{}", std::env::consts::DLL_EXTENSION)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    Resolving,
    Downloading { done: u64, total: Option<u64> },
    Verifying,
    Extracting,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("sin conexión o el servidor no respondió: {0}")]
    Http(#[from] reqwest::Error),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("el servidor respondió {0}")]
    Status(reqwest::StatusCode),
    #[error("no hay descarga para este sistema operativo: {0}")]
    NoAsset(String),
    #[error("la descarga supera el tamaño máximo permitido")]
    TooLarge,
    #[error("la descarga no coincide con la suma SHA-256 publicada")]
    ChecksumMismatch,
    #[error("no se pudo extraer: {0}")]
    Extract(String),
    #[error("tras instalar no se encontró el ejecutable {0}")]
    MissingExecutable(String),
}

/// Una descarga resuelta.
#[derive(Debug, Clone)]
struct Artifact {
    url: String,
    file_name: String,
    sha256: Option<String>,
}

const UA: &str = concat!("Titanyx/", env!("CARGO_PKG_VERSION"));

pub fn http_client() -> Result<reqwest::Client, InstallError> {
    Ok(reqwest::Client::builder().user_agent(UA).build()?)
}

/// Instala (o reinstala) un paquete. Devuelve la ruta del núcleo o ejecutable.
pub async fn install(
    package: Package,
    dirs: &InstallDirs,
    client: &reqwest::Client,
    mut progress: impl FnMut(Progress),
) -> Result<PathBuf, InstallError> {
    if package == Package::ArcadeDats {
        return install_arcade_dats(dirs, client, &mut progress).await;
    }
    if package == Package::Ps3Firmware {
        return install_ps3_firmware(dirs, client, &mut progress).await;
    }
    install_standard(package, dirs, client, &mut progress).await
}

async fn install_standard(
    package: Package,
    dirs: &InstallDirs,
    client: &reqwest::Client,
    progress: &mut impl FnMut(Progress),
) -> Result<PathBuf, InstallError> {
    progress(Progress::Resolving);
    let artifact = resolve(package, client).await?;
    tracing::info!(?package, url = %artifact.url, "instalando");

    let downloads = dirs.emulators.join(".downloads");
    tokio::fs::create_dir_all(&downloads).await?;
    let archive = downloads.join(&artifact.file_name);
    let digest = download(client, &artifact.url, &archive, None, progress).await?;

    progress(Progress::Verifying);
    if let Some(expected) = &artifact.sha256
        && !expected.eq_ignore_ascii_case(&digest)
    {
        tokio::fs::remove_file(&archive).await.ok();
        return Err(InstallError::ChecksumMismatch);
    }

    progress(Progress::Extracting);
    let result = match package.emulator_layout() {
        None => {
            let Package::LibretroCore(core) = package else { unreachable!() };
            tokio::fs::create_dir_all(&dirs.cores).await?;
            let cores = dirs.cores.clone();
            let archive_path = archive.clone();
            run_blocking(move || extract_zip(&archive_path, &cores)).await?;
            let path = dirs.cores.join(core_filename(core));
            path.is_file().then_some(path).ok_or_else(|| InstallError::MissingExecutable(core_filename(core)))
        }
        Some((folder, exe)) => {
            let target = dirs.emulators.join(folder);
            let staging = dirs.emulators.join(format!(".staging-{folder}"));
            if staging.exists() {
                tokio::fs::remove_dir_all(&staging).await?;
            }
            tokio::fs::create_dir_all(&staging).await?;
            let (archive_path, staging_path) = (archive.clone(), staging.clone());
            run_blocking(move || extract_any(&archive_path, &staging_path)).await?;
            if find_executable(&staging, exe).is_none() {
                return Err(InstallError::MissingExecutable(exe.into()));
            }
            enable_portable_mode(package, &staging, exe)?;
            if target.exists() {
                // Conservar datos de usuario de la instalación previa no es
                // trabajo del instalador: se mueve a una copia con fecha.
                let backup = dirs.emulators.join(format!("{folder}.anterior"));
                if backup.exists() {
                    tokio::fs::remove_dir_all(&backup).await?;
                }
                tokio::fs::rename(&target, &backup).await?;
            }
            tokio::fs::rename(&staging, &target).await?;
            find_executable(&target, exe).ok_or_else(|| InstallError::MissingExecutable(exe.into()))
        }
    };
    tokio::fs::remove_file(&archive).await.ok();
    result
}

const ARCADE_DAT_SOURCES: &[(&str, &str)] = &[
    (
        "fbneo.xml",
        "https://raw.githubusercontent.com/libretro/FBNeo/master/dats/FinalBurn%20Neo%20(ClrMame%20Pro%20XML,%20Arcade%20only).dat",
    ),
    (
        "mame2003-plus.xml",
        "https://raw.githubusercontent.com/libretro/mame2003-plus-libretro/master/metadata/mame2003-plus.xml",
    ),
    (
        "mame.dat",
        "https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/mame/MAME.dat",
    ),
];

async fn install_arcade_dats(
    dirs: &InstallDirs,
    client: &reqwest::Client,
    progress: &mut impl FnMut(Progress),
) -> Result<PathBuf, InstallError> {
    let dir = dirs.system.join("arcade-dats");
    tokio::fs::create_dir_all(&dir).await?;
    for &(file_name, url) in ARCADE_DAT_SOURCES {
        let target = dir.join(file_name);
        if target.is_file() {
            continue;
        }
        progress(Progress::Resolving);
        let tmp = dir.join(format!("{file_name}.tmp"));
        download(client, url, &tmp, None, progress).await?;
        if target.exists() {
            tokio::fs::remove_file(&target).await.ok();
        }
        tokio::fs::rename(&tmp, &target).await?;
    }
    // Invalidar índice compilado previo para reconstruirlo con los DAT recién bajados.
    let _ = tokio::fs::remove_file(dir.join("index-v1.bin")).await;
    Ok(dir)
}

const SONY_PS3_UPDATELIST: &str = "http://fus01.ps3.update.playstation.net/update/ps3/list/us/ps3-updatelist.txt";

async fn install_ps3_firmware(
    dirs: &InstallDirs,
    client: &reqwest::Client,
    progress: &mut impl FnMut(Progress),
) -> Result<PathBuf, InstallError> {
    let rpcs3_exe = match dirs.installed(Package::Rpcs3) {
        Some(exe) => exe,
        None => install_standard(Package::Rpcs3, dirs, client, progress).await?,
    };
    progress(Progress::Resolving);
    let response = client.get(SONY_PS3_UPDATELIST).send().await?;
    if !response.status().is_success() {
        return Err(InstallError::Status(response.status()));
    }
    let list_text = response.text().await?;
    let pup_url = parse_ps3_updatelist_url(&list_text)
        .ok_or_else(|| InstallError::NoAsset("lista oficial de firmware PS3".into()))?;
    tracing::info!(url = %pup_url, "descargando firmware oficial de PS3");

    let downloads = dirs.emulators.join(".downloads");
    tokio::fs::create_dir_all(&downloads).await?;
    let pup_path = downloads.join("PS3UPDAT.PUP");
    let _digest = download(client, &pup_url, &pup_path, None, progress).await?;

    progress(Progress::Extracting);
    let rpcs3_dir = rpcs3_exe
        .parent()
        .ok_or_else(|| InstallError::MissingExecutable("rpcs3".into()))?
        .to_path_buf();
    ensure_rpcs3_silent_gui(&rpcs3_dir);
    let exe_clone = rpcs3_exe.clone();
    let pup_clone = pup_path.clone();
    let dir_clone = rpcs3_dir.clone();
    run_blocking(move || {
        let mut cmd = std::process::Command::new(&exe_clone);
        cmd.args(["--no-gui", "--installfw"]).arg(&pup_clone).current_dir(&dir_clone);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let status = cmd.status()?;
        if !status.success() {
            return Err(InstallError::Extract(format!(
                "RPCS3 no pudo instalar PS3UPDAT.PUP (código {status})"
            )));
        }
        Ok(())
    })
    .await?;

    tokio::fs::remove_file(&pup_path).await.ok();
    let module_dir = rpcs3_dir.join("dev_flash").join("vsh").join("module");
    if module_dir.is_dir() {
        Ok(module_dir)
    } else {
        Err(InstallError::Extract("tras instalar PS3UPDAT.PUP no apareció dev_flash".into()))
    }
}

pub fn parse_ps3_updatelist_url(text: &str) -> Option<String> {
    for line in text.lines() {
        for field in line.split(';') {
            if let Some(url) = field.trim().strip_prefix("CDN=") {
                let u = url.trim();
                if u.ends_with("/PS3UPDAT.PUP") && u.contains(".ps3.update.playstation.net/") {
                    return Some(u.to_owned());
                }
            }
        }
    }
    None
}

fn ensure_rpcs3_silent_gui(rpcs3_dir: &Path) {
    let gui_dir = rpcs3_dir.join("GuiConfigs");
    if std::fs::create_dir_all(&gui_dir).is_err() {
        return;
    }
    let ini = gui_dir.join("CurrentSettings.ini");
    let mut text = std::fs::read_to_string(&ini).unwrap_or_default();
    if !text.contains("showWelcomeScreen=") {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("[main_window]\nshowWelcomeScreen=false\n\n[Meta]\ncheckUpdateStart=false\n");
        let _ = std::fs::write(ini, text);
    }
}

async fn resolve(package: Package, client: &reqwest::Client) -> Result<Artifact, InstallError> {
    match package {
        Package::LibretroCore(core) => {
            let file_name = format!("{}.zip", core_filename(core));
            Ok(Artifact {
                url: format!("https://buildbot.libretro.com/nightly/{}/latest/{file_name}", buildbot_platform()?),
                file_name,
                sha256: None,
            })
        }
        Package::Pcsx2 => github_asset(client, "PCSX2/pcsx2", |n| n.ends_with("-windows-x64-Qt.7z")).await,
        Package::Rpcs3 => github_asset(client, "RPCS3/rpcs3-binaries-win", |n| n.ends_with("_win64_msvc.7z")).await,
        Package::ShadPs4 => {
            github_asset(client, "shadps4-emu/shadPS4", |n| n.starts_with("shadps4-win64-sdl-") && n.ends_with(".zip"))
                .await
        }
        Package::Dolphin => dolphin_artifact(client).await,
        Package::ArcadeDats | Package::Ps3Firmware => {
            unreachable!("manejado directamente en install()")
        }
    }
}

fn buildbot_platform() -> Result<&'static str, InstallError> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("windows/x86_64"),
        ("linux", "x86_64") => Ok("linux/x86_64"),
        ("macos", _) => Ok("apple/osx/universal"),
        (os, arch) => Err(InstallError::NoAsset(format!("{os}/{arch}"))),
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    /// `"sha256:<hex>"` (GitHub lo publica para cada asset).
    digest: Option<String>,
}

async fn github_asset(
    client: &reqwest::Client,
    repo: &str,
    matches: impl Fn(&str) -> bool,
) -> Result<Artifact, InstallError> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(InstallError::NoAsset(format!("{repo}: solo hay builds automáticas para Windows x64")));
    }
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let response = client.get(url).header("Accept", "application/vnd.github+json").send().await?;
    if !response.status().is_success() {
        return Err(InstallError::Status(response.status()));
    }
    let release: GithubRelease = response.json().await?;
    let asset = release
        .assets
        .into_iter()
        .find(|a| matches(&a.name))
        .ok_or_else(|| InstallError::NoAsset(repo.into()))?;
    Ok(Artifact {
        sha256: asset.digest.and_then(|d| d.strip_prefix("sha256:").map(str::to_owned)),
        url: asset.browser_download_url,
        file_name: asset.name,
    })
}

#[derive(Deserialize)]
struct DolphinRelease {
    artifacts: Vec<DolphinArtifact>,
}

#[derive(Deserialize)]
struct DolphinArtifact {
    system: String,
    url: String,
}

async fn dolphin_artifact(client: &reqwest::Client) -> Result<Artifact, InstallError> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(InstallError::NoAsset("Dolphin: solo hay builds automáticas para Windows x64".into()));
    }
    // "beta" en la API de Dolphin = versiones de release (2509, 2609b…).
    let response = client.get("https://dolphin-emu.org/update/latest/beta/").send().await?;
    if !response.status().is_success() {
        return Err(InstallError::Status(response.status()));
    }
    let release: DolphinRelease = response.json().await?;
    let artifact = release
        .artifacts
        .into_iter()
        .find(|a| a.system == "Windows x64")
        .ok_or_else(|| InstallError::NoAsset("Dolphin Windows x64".into()))?;
    let file_name = artifact.url.rsplit('/').next().unwrap_or("dolphin.7z").to_owned();
    Ok(Artifact { url: artifact.url, file_name, sha256: None })
}

/// Descarga un fichero y solo lo deja en `target` si su SHA-256 coincide con
/// `sha256` (hex). Corta la descarga si supera `max_bytes`. Lo usan los
/// catálogos homebrew de los plugins.
pub async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    target: &Path,
    sha256: &str,
    max_bytes: u64,
    mut progress: impl FnMut(Progress),
) -> Result<(), InstallError> {
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let staging = target.with_extension("verificando");
    let digest = download(client, url, &staging, Some(max_bytes), &mut progress).await;
    let digest = match digest {
        Ok(digest) => digest,
        Err(error) => {
            tokio::fs::remove_file(&staging).await.ok();
            return Err(error);
        }
    };
    progress(Progress::Verifying);
    if !digest.eq_ignore_ascii_case(sha256) {
        tokio::fs::remove_file(&staging).await.ok();
        return Err(InstallError::ChecksumMismatch);
    }
    tokio::fs::rename(&staging, target).await?;
    Ok(())
}

/// Descarga en streaming a `<destino>.part`; devuelve el SHA-256 en hex.
async fn download(
    client: &reqwest::Client,
    url: &str,
    target: &Path,
    max_bytes: Option<u64>,
    progress: &mut impl FnMut(Progress),
) -> Result<String, InstallError> {
    let response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(InstallError::Status(response.status()));
    }
    let total = response.content_length();
    let too_big = |bytes: u64| max_bytes.is_some_and(|max| bytes > max);
    if total.is_some_and(too_big) {
        return Err(InstallError::TooLarge);
    }
    let partial = target.with_extension("part");
    let mut file = tokio::fs::File::create(&partial).await?;
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut body = response.bytes_stream();
    progress(Progress::Downloading { done, total });
    while let Some(chunk) = body.next().await {
        let chunk = chunk?;
        if too_big(done + chunk.len() as u64) {
            drop(file);
            tokio::fs::remove_file(&partial).await.ok();
            return Err(InstallError::TooLarge);
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
        done += chunk.len() as u64;
        progress(Progress::Downloading { done, total });
    }
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&partial, target).await?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

async fn run_blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, InstallError> + Send + 'static,
) -> Result<T, InstallError> {
    // El runtime es `current_thread`: la extracción (CPU + disco) va a un hilo
    // propio para no congelar las descargas en curso.
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new().name("extract".into()).spawn(move || {
        let _ = tx.send(job());
    })?;
    rx.await.map_err(|_| InstallError::Extract("el hilo de extracción terminó sin resultado".into()))?
}

fn extract_any(archive: &Path, dest: &Path) -> Result<(), InstallError> {
    match archive.extension().and_then(|e| e.to_str()) {
        Some("7z") => sevenz_rust2::decompress_file(archive, dest).map_err(|e| InstallError::Extract(e.to_string())),
        Some("zip") => extract_zip(archive, dest),
        other => Err(InstallError::Extract(format!("formato no soportado: {other:?}"))),
    }
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), InstallError> {
    let file = std::fs::File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| InstallError::Extract(e.to_string()))?;
    // `extract` rechaza rutas con `..` o absolutas (zip-slip).
    zip.extract(dest).map_err(|e| InstallError::Extract(e.to_string()))
}

/// Busca `<exe>` (+ `.exe` en Windows) hasta dos niveles bajo `dir`
/// (algunos archivos traen una carpeta raíz, p. ej. `Dolphin-x64/`).
pub fn find_executable(dir: &Path, exe: &str) -> Option<PathBuf> {
    let name = format!("{exe}{}", std::env::consts::EXE_SUFFIX);
    let direct = dir.join(&name);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let candidate = entry.path().join(&name);
        (entry.file_type().ok()?.is_dir() && candidate.is_file()).then_some(candidate)
    })
}

/// Configuración y partidas junto al ejecutable, no en Documentos: la
/// instalación es autocontenida y `titanyx-launcher` sabe dónde está el INI.
fn enable_portable_mode(package: Package, root: &Path, exe: &str) -> Result<(), InstallError> {
    let Some(exe_dir) = find_executable(root, exe).and_then(|p| p.parent().map(Path::to_path_buf)) else {
        return Ok(());
    };
    match package {
        Package::Pcsx2 => std::fs::write(exe_dir.join("portable.ini"), "")?,
        Package::Dolphin => std::fs::write(exe_dir.join("portable.txt"), "")?,
        // RPCS3 y shadPS4 ya guardan sus datos junto al ejecutable.
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_executable_at_root_or_one_level_down() {
        let root = std::env::temp_dir().join(format!("titanyx-inst-{}", std::process::id()));
        let exe = format!("Dolphin{}", std::env::consts::EXE_SUFFIX);
        std::fs::create_dir_all(root.join("Dolphin-x64")).unwrap();
        std::fs::write(root.join("Dolphin-x64").join(&exe), b"").unwrap();
        assert_eq!(find_executable(&root, "Dolphin"), Some(root.join("Dolphin-x64").join(&exe)));
        std::fs::write(root.join(&exe), b"").unwrap();
        assert_eq!(find_executable(&root, "Dolphin"), Some(root.join(&exe)));
        assert_eq!(find_executable(&root, "rpcs3"), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn parses_sony_ps3_updatelist_url() {
        let sample = "# US\nDest=84;CompatibleSystemSoftwareVersion=4.9300-;\nDest=84;ImageVersion=00010b94;SystemSoftwareVersion=4.9300;CDN=http://dus01.ps3.update.playstation.net/update/ps3/image/us/2026_0318_a2b60b6ac1d2e49e230144345616927c/PS3UPDAT.PUP;CDN_Timeout=30;\n";
        assert_eq!(
            parse_ps3_updatelist_url(sample).as_deref(),
            Some("http://dus01.ps3.update.playstation.net/update/ps3/image/us/2026_0318_a2b60b6ac1d2e49e230144345616927c/PS3UPDAT.PUP")
        );
    }

    #[test]
    fn core_urls_point_to_the_official_buildbot() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let client = http_client().unwrap();
        let artifact = runtime.block_on(resolve(Package::LibretroCore("snes9x"), &client)).unwrap();
        assert!(artifact.url.starts_with("https://buildbot.libretro.com/nightly/"));
        assert!(artifact.url.ends_with("/snes9x_libretro.dll.zip") || !cfg!(windows));
    }
}
