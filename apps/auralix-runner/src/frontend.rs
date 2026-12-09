use std::cell::RefCell;
use std::rc::Rc;

use auralix_input::{MAX_PORTS, PortState};
use auralix_libretro::{Frontend, PixelFormat, VideoFrame};
use sdl3::audio::AudioStreamOwner;

/// Estado compartido entre el bucle principal y los callbacks del núcleo
/// (mismo hilo: `Rc<RefCell>` basta, sin atómicos ni locks).
#[derive(Default)]
pub struct Shared {
    /// Un único buffer XRGB8888 reutilizado: no se asigna nada por frame.
    pub frame: Vec<u8>,
    pub frame_size: Option<(u32, u32)>,
    pub ports: [PortState; MAX_PORTS],
    pub audio: Option<AudioStreamOwner>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").field("frame_size", &self.frame_size).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct RunnerFrontend {
    shared: Rc<RefCell<Shared>>,
    audio_bytes: Vec<u8>,
}

impl RunnerFrontend {
    pub fn new(shared: Rc<RefCell<Shared>>) -> Self {
        Self { shared, audio_bytes: Vec::with_capacity(16 * 1024) }
    }
}

impl Frontend for RunnerFrontend {
    fn video_frame(&mut self, frame: VideoFrame<'_>) {
        let VideoFrame::Software { data, width, height, pitch, format } = frame else {
            // Duplicate: se conserva el último frame.
            // Hardware: lo resolverá el backend GL (ver docs/ARCHITECTURE.md).
            return;
        };
        let mut shared = self.shared.borrow_mut();
        let row_out = width as usize * 4;
        shared.frame.resize(row_out * height as usize, 0);
        for (y, out_row) in shared.frame.chunks_exact_mut(row_out).enumerate() {
            let in_row = &data[y * pitch..];
            convert_row(format, in_row, out_row, width as usize);
        }
        shared.frame_size = Some((width, height));
    }

    fn audio_batch(&mut self, interleaved: &[i16]) {
        let shared = self.shared.borrow();
        let Some(stream) = shared.audio.as_ref() else { return };
        self.audio_bytes.clear();
        self.audio_bytes.extend(interleaved.iter().flat_map(|s| s.to_le_bytes()));
        if let Err(error) = stream.put_data(&self.audio_bytes) {
            tracing::warn!(%error, "audio descartado");
        }
    }

    fn input_poll(&mut self) {}

    fn input_state(&mut self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        self.shared
            .borrow()
            .ports
            .get(port as usize)
            .map_or(0, |state| state.query(device, index, id))
    }
}

/// Normaliza a XRGB8888 (little-endian: B, G, R, X en memoria).
fn convert_row(format: PixelFormat, input: &[u8], output: &mut [u8], width: usize) {
    match format {
        PixelFormat::Xrgb8888 => output.copy_from_slice(&input[..width * 4]),
        PixelFormat::Rgb565 | PixelFormat::Xrgb1555 => {
            for (px, out) in input.chunks_exact(2).take(width).zip(output.chunks_exact_mut(4)) {
                let v = u16::from_le_bytes([px[0], px[1]]);
                let (r, g, b) = if format == PixelFormat::Rgb565 {
                    (((v >> 11) & 0x1f) << 3, ((v >> 5) & 0x3f) << 2, (v & 0x1f) << 3)
                } else {
                    (((v >> 10) & 0x1f) << 3, ((v >> 5) & 0x1f) << 3, (v & 0x1f) << 3)
                };
                out.copy_from_slice(&[b as u8, g as u8, r as u8, 0xff]);
            }
        }
    }
}
