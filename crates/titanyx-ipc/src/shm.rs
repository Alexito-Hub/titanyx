//! Framebuffer compartido de baja latencia entre `titanyx-runner` y la UI de Titanyx.
//!
//! Usa un fichero temporal mapeado en memoria (`memmap2`) con doble búfer RGBA8
//! y cabecera atómica de 128 bytes:
//! - El runner escribe cada frame sin abrir ventana propia y sin asignar heap.
//! - Titanyx lee el frame más reciente para pintarlo dentro de su propia ventana
//!   y escribe el estado del teclado y volumen en tiempo real.
//! - Al cerrar la partida el fichero se elimina automáticamente (0 bytes residuales).

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use memmap2::MmapMut;

use crate::controls::MAX_PLAYERS;

pub const SHM_MAGIC: u32 = 0x4155_5246; // "AURF"
/// Cabe 1080p y PS2 a 2x. El fichero solo ocupa RAM en la parte que se usa.
pub const MAX_FB_WIDTH: u32 = 1920;
pub const MAX_FB_HEIGHT: u32 = 1440;
pub const SLOT_BYTES: usize = (MAX_FB_WIDTH as usize) * (MAX_FB_HEIGHT as usize) * 4;
pub const HEADER_SIZE: usize = 128;
pub const SHM_TOTAL_BYTES: usize = HEADER_SIZE + SLOT_BYTES * 2;

#[repr(C)]
struct ShmHeader {
    magic: AtomicU32,
    width: AtomicU32,
    height: AtomicU32,
    aspect_x1000: AtomicU32,
    fps_x100: AtomicU32,
    volume_pct: AtomicU32,
    muted: AtomicU32,
    auto_save_on_exit: AtomicU32,
    /// Teclado de cada jugador: bit `n` = `PadTarget` con valor `n`.
    keyboard: [AtomicU32; MAX_PLAYERS],
    paused: AtomicU32,
    frame_seq: AtomicU64,
}

const _: () = assert!(std::mem::size_of::<ShmHeader>() <= HEADER_SIZE);

/// Extremo propietario (vive en `titanyx` mientras dura la partida).
pub struct ShmHost {
    path: PathBuf,
    mmap: Option<MmapMut>,
}

impl std::fmt::Debug for ShmHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShmHost")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl ShmHost {
    pub fn create(
        path: PathBuf,
        volume_pct: u8,
        muted: bool,
        auto_save_on_exit: bool,
    ) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        file.set_len(SHM_TOTAL_BYTES as u64)?;
        // SAFETY: el fichero tiene tamaño fijo `SHM_TOTAL_BYTES` y solo lo comparten Titanyx y su runner hijo.
        let mmap = unsafe { MmapMut::map_mut(&file)? };
        let host = Self {
            path,
            mmap: Some(mmap),
        };
        let hdr = host.header();
        hdr.magic.store(SHM_MAGIC, Ordering::Relaxed);
        hdr.width.store(0, Ordering::Relaxed);
        hdr.height.store(0, Ordering::Relaxed);
        hdr.aspect_x1000.store(1333, Ordering::Relaxed);
        hdr.fps_x100.store(0, Ordering::Relaxed);
        hdr.volume_pct
            .store(u32::from(volume_pct.min(100)), Ordering::Relaxed);
        hdr.muted.store(u32::from(muted), Ordering::Relaxed);
        hdr.auto_save_on_exit
            .store(u32::from(auto_save_on_exit), Ordering::Relaxed);
        hdr.keyboard
            .iter()
            .for_each(|mask| mask.store(0, Ordering::Relaxed));
        hdr.paused.store(0, Ordering::Relaxed);
        hdr.frame_seq.store(0, Ordering::Release);
        Ok(host)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn header(&self) -> &ShmHeader {
        let mmap = self.mmap.as_ref().expect("mmap activo");
        // SAFETY: los primeros `HEADER_SIZE` bytes contienen un `ShmHeader` inicializado y alineado a página.
        unsafe { &*(mmap.as_ptr().cast::<ShmHeader>()) }
    }

    /// Teclas que mantiene pulsadas cada jugador, como máscara de `PadTarget`.
    pub fn set_keyboard(&self, masks: [u32; MAX_PLAYERS]) {
        for (slot, mask) in self.header().keyboard.iter().zip(masks) {
            slot.store(mask, Ordering::Relaxed);
        }
    }

    pub fn set_audio(&self, volume_pct: u8, muted: bool) {
        let hdr = self.header();
        hdr.volume_pct
            .store(u32::from(volume_pct.min(100)), Ordering::Relaxed);
        hdr.muted.store(u32::from(muted), Ordering::Relaxed);
    }

    pub fn set_auto_save_on_exit(&self, enabled: bool) {
        self.header()
            .auto_save_on_exit
            .store(u32::from(enabled), Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.header()
            .paused
            .store(u32::from(paused), Ordering::Relaxed);
    }

    pub fn fps(&self) -> f32 {
        self.header().fps_x100.load(Ordering::Relaxed) as f32 / 100.0
    }

    pub fn aspect_ratio(&self) -> f32 {
        let raw = self.header().aspect_x1000.load(Ordering::Relaxed);
        if raw < 300 || raw > 4000 {
            4.0 / 3.0
        } else {
            raw as f32 / 1000.0
        }
    }

    /// Copia el frame RGBA8 más reciente si avanzó respecto a `last_seq`.
    pub fn latest_frame(&self, last_seq: &mut u64, dst_rgba: &mut Vec<u8>) -> Option<(u32, u32)> {
        let hdr = self.header();
        let seq = hdr.frame_seq.load(Ordering::Acquire);
        if seq == 0 || seq == *last_seq {
            return None;
        }
        let w = hdr.width.load(Ordering::Relaxed).min(MAX_FB_WIDTH);
        let h = hdr.height.load(Ordering::Relaxed).min(MAX_FB_HEIGHT);
        if w == 0 || h == 0 {
            return None;
        }
        let bytes = (w as usize) * (h as usize) * 4;
        if bytes > SLOT_BYTES {
            return None;
        }
        let slot = (seq & 1) as usize;
        let offset = HEADER_SIZE + slot * SLOT_BYTES;
        let mmap = self.mmap.as_ref()?;
        dst_rgba.resize(bytes, 0);
        dst_rgba.copy_from_slice(&mmap[offset..offset + bytes]);
        // Si el escritor dio dos vueltas mientras copiábamos, ignoramos este frame y leemos el siguiente.
        let seq_after = hdr.frame_seq.load(Ordering::Acquire);
        if seq_after.wrapping_sub(seq) > 1 {
            return None;
        }
        *last_seq = seq;
        Some((w, h))
    }
}

impl Drop for ShmHost {
    fn drop(&mut self) {
        // En Windows el fichero debe desmapearse antes de borrarse.
        self.mmap.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Extremo productor (vive en `titanyx-runner`).
pub struct ShmClient {
    mmap: MmapMut,
}

impl std::fmt::Debug for ShmClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShmClient").finish_non_exhaustive()
    }
}

impl ShmClient {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        if file.metadata()?.len() < SHM_TOTAL_BYTES as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "framebuffer compartido incompleto",
            ));
        }
        // SAFETY: `ShmHost` garantiza tamaño fijo `SHM_TOTAL_BYTES` mientras dure la sesión.
        let mmap = unsafe { MmapMut::map_mut(&file)? };
        let client = Self { mmap };
        if client.header().magic.load(Ordering::Acquire) != SHM_MAGIC {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "cabecera SHM inválida",
            ));
        }
        Ok(client)
    }

    fn header(&self) -> &ShmHeader {
        // SAFETY: validado contra `SHM_MAGIC` y alineado al inicio de la página mapeada.
        unsafe { &*(self.mmap.as_ptr().cast::<ShmHeader>()) }
    }

    pub fn publish_frame(&mut self, rgba: &[u8], width: u32, height: u32, aspect: f32, fps: f32) {
        let w = width.min(MAX_FB_WIDTH);
        let h = height.min(MAX_FB_HEIGHT);
        if w == 0 || h == 0 {
            return;
        }
        let row_src = (width as usize) * 4;
        let row_dst = (w as usize) * 4;
        let total = row_dst * (h as usize);
        if total > SLOT_BYTES || rgba.len() < row_src * (h as usize) {
            return;
        }
        let next_seq = self
            .header()
            .frame_seq
            .load(Ordering::Relaxed)
            .wrapping_add(1);
        let slot = (next_seq & 1) as usize;
        let offset = HEADER_SIZE + slot * SLOT_BYTES;
        if row_src == row_dst {
            self.mmap[offset..offset + total].copy_from_slice(&rgba[..total]);
        } else {
            for y in 0..h as usize {
                let s = y * row_src;
                let d = offset + y * row_dst;
                self.mmap[d..d + row_dst].copy_from_slice(&rgba[s..s + row_dst]);
            }
        }
        let hdr = self.header();
        hdr.width.store(w, Ordering::Relaxed);
        hdr.height.store(h, Ordering::Relaxed);
        let aspect_i = (aspect.clamp(0.5, 4.0) * 1000.0).round() as u32;
        hdr.aspect_x1000.store(aspect_i, Ordering::Relaxed);
        let fps_i = (fps.clamp(0.0, 999.0) * 100.0).round() as u32;
        hdr.fps_x100.store(fps_i, Ordering::Relaxed);
        hdr.frame_seq.store(next_seq, Ordering::Release);
    }

    pub fn keyboard(&self) -> [u32; MAX_PLAYERS] {
        std::array::from_fn(|player| self.header().keyboard[player].load(Ordering::Relaxed))
    }

    pub fn audio_gain(&self) -> f32 {
        let hdr = self.header();
        if hdr.muted.load(Ordering::Relaxed) != 0 {
            return 0.0;
        }
        (hdr.volume_pct.load(Ordering::Relaxed).min(100) as f32) / 100.0
    }

    pub fn auto_save_on_exit(&self) -> bool {
        self.header().auto_save_on_exit.load(Ordering::Relaxed) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_frames_and_controls_in_shm() {
        let path =
            std::env::temp_dir().join(format!("titanyx-shm-test-{}.shm", std::process::id()));
        let host = ShmHost::create(path.clone(), 80, false, true).unwrap();
        let mut client = ShmClient::open(&path).unwrap();

        host.set_keyboard([0b1010, 1 << 23, 0, 1]);
        assert_eq!(client.keyboard(), [0b1010, 1 << 23, 0, 1]);
        assert!((client.audio_gain() - 0.8).abs() < 0.01);
        assert!(client.auto_save_on_exit());

        let px = vec![0xAAu8; 4 * 4 * 4];
        client.publish_frame(&px, 4, 4, 4.0 / 3.0, 60.0);

        let mut seq = 0;
        let mut out = Vec::new();
        assert_eq!(host.latest_frame(&mut seq, &mut out), Some((4, 4)));
        assert_eq!(out, px);
        assert_eq!(host.latest_frame(&mut seq, &mut out), None);
        assert!((host.fps() - 60.0).abs() < 0.1);

        drop(client);
        drop(host);
        assert!(!path.exists());
    }
}
