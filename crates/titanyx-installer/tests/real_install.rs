//! Instalación real desde las fuentes oficiales (descarga ~27 MB).
//!
//! ```text
//! cargo test -p titanyx-installer --test real_install -- --ignored --nocapture
//! ```

use titanyx_installer::{InstallDirs, Package, Progress, http_client, install};

#[tokio::test(flavor = "current_thread")]
#[ignore = "descarga de internet"]
async fn installs_core_and_pcsx2() {
    let root = std::env::temp_dir().join(format!("titanyx-real-install-{}", std::process::id()));
    let dirs = InstallDirs { cores: root.join("cores"), emulators: root.join("emulators"), system: root.join("system") };
    let client = http_client().unwrap();

    for package in [Package::LibretroCore("pcsx_rearmed"), Package::Pcsx2] {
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
        println!("{}: {} ({:.1} MB de {:?})", package.display_name(), path.display(), done as f64 / 1e6, total);
        assert_eq!(dirs.installed(package), Some(path.clone()));
        if package == Package::Pcsx2 {
            assert!(path.parent().unwrap().join("portable.ini").exists(), "modo portable activado");
        }
    }
    assert!(!root.join("emulators").join(".downloads").read_dir().unwrap().any(|_| true), "sin restos de descarga");
    std::fs::remove_dir_all(&root).ok();
}
