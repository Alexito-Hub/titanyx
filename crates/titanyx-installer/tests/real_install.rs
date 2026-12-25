//! Instalación real desde las fuentes oficiales (descarga ~220 MB).
//!
//! ```text
//! cargo test -p titanyx-installer --test real_install -- --ignored --nocapture
//! ```

use titanyx_installer::{InstallDirs, Package, Progress, http_client, install};

#[tokio::test(flavor = "current_thread")]
#[ignore = "descarga 206 MB del servidor de Sony"]
async fn verifies_ps3_firmware_from_sony() {
    let root = std::env::temp_dir().join(format!("titanyx-ps3-download-{}", std::process::id()));
    let dirs = InstallDirs {
        cores: root.join("cores"),
        emulators: root.join("emulators"),
        system: root.join("system"),
    };
    let client = http_client().unwrap();
    let path = install(Package::Ps3Firmware, &dirs, &client, |_| {})
        .await
        .unwrap();
    assert_eq!(path.metadata().unwrap().len(), 206_197_916);
    assert_eq!(dirs.installed(Package::Ps3Firmware), Some(path.clone()));
    let cached = install(Package::Ps3Firmware, &dirs, &client, |progress| {
        assert_eq!(
            progress,
            Progress::Resolving,
            "no debe descargar el firmware dos veces"
        );
    })
    .await
    .unwrap();
    assert_eq!(cached, path);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "descarga de internet"]
async fn installs_cores_with_their_support_files() {
    let root = std::env::temp_dir().join(format!("titanyx-real-install-{}", std::process::id()));
    let dirs = InstallDirs {
        cores: root.join("cores"),
        emulators: root.join("emulators"),
        system: root.join("system"),
    };
    let client = http_client().unwrap();

    for package in [
        Package::LibretroCore("pcsx_rearmed"),
        Package::LibretroCore("dolphin"),
    ] {
        assert!(dirs.installed(package).is_none());
        let mut last = None;
        let path = install(package, &dirs, &client, |p| {
            if let Progress::Downloading { done, total } = &p {
                last = Some((*done, *total));
            }
        })
        .await
        .unwrap();
        let (done, total) = last.unwrap();
        println!(
            "{}: {} ({:.1} MB de {:?})",
            package.display_name(),
            path.display(),
            done as f64 / 1e6,
            total
        );
        assert_eq!(dirs.installed(package), Some(path.clone()));
    }
    assert!(
        dirs.emulators.join("dolphin-emu").join("Sys").is_dir(),
        "Dolphin trae sus archivos de apoyo"
    );
    assert!(
        !root
            .join("emulators")
            .join(".downloads")
            .read_dir()
            .unwrap()
            .any(|_| true),
        "sin restos de descarga"
    );
    std::fs::remove_dir_all(&root).ok();
}
