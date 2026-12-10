use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha1::{Digest, Sha1};

/// Buffer fijo: hashear una ISO de PS2 de 4 GB usa 64 KiB de RAM, no 4 GB.
const CHUNK: usize = 64 * 1024;

#[derive(Debug, Clone)]
pub struct Hashes {
    pub crc32: u32,
    pub sha1: [u8; 20],
}

impl Hashes {
    pub fn sha1_hex(&self) -> String {
        self.sha1.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// CRC32 + SHA-1 en una sola pasada. Son las claves de las DAT de
/// No-Intro/Redump y de `libretro-database` para identificar el juego.
pub fn hash_file(path: &Path) -> io::Result<Hashes> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; CHUNK];
    let mut crc = crc32fast::Hasher::new();
    let mut sha = Sha1::new();
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        crc.update(&buffer[..read]);
        sha.update(&buffer[..read]);
    }
    Ok(Hashes {
        crc32: crc.finalize(),
        sha1: sha.finalize().into(),
    })
}
