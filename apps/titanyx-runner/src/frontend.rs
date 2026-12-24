use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use sdl3::audio::AudioStreamOwner;
use titanyx_input::{MAX_PORTS, PortState};
use titanyx_libretro::ffi::{retro_game_geometry, retro_hw_render_callback, retro_system_av_info};
use titanyx_libretro::{Frontend, InputSource, PixelFormat, VideoFrame};

use crate::gpu::GpuContext;

/// Mandos de este frame. Con cerrojo porque el núcleo puede leerlos desde un
/// hilo propio.
#[derive(Debug, Default)]
pub struct Ports {
    state: Mutex<[PortState; MAX_PORTS]>,
    /// Vibración que pide el juego: `[motor grande, motor pequeño]`.
    rumble: Mutex<[[u16; 2]; MAX_PORTS]>,
}

impl Ports {
    pub fn set(&self, ports: [PortState; MAX_PORTS]) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = ports;
    }

    pub fn rumble(&self) -> [[u16; 2]; MAX_PORTS] {
        *self.rumble.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl InputSource for Ports {
    fn input_state(&self, port: u32, device: u32, index: u32, id: u32) -> i16 {
        let ports = self.state.lock().unwrap_or_else(|e| e.into_inner());
        ports
            .get(port as usize)
            .map_or(0, |state| state.query(device, index, id))
    }

    fn set_rumble(&self, port: u32, strong: bool, strength: u16) {
        let mut rumble = self.rumble.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(motors) = rumble.get_mut(port as usize) {
            motors[usize::from(!strong)] = strength;
        }
    }
}

/// Estado compartido entre el bucle principal y los callbacks del núcleo
/// (mismo hilo: `Rc<RefCell>` basta, sin atómicos ni locks).
pub struct Shared {
    /// Un único buffer reutilizado: RGBA8 si `rgba_output`, o XRGB8888 (BGRA) para SDL directo.
    pub frame: Vec<u8>,
    pub(crate) scratch: Vec<u8>,
    pub frame_size: Option<(u32, u32)>,
    pub rgba_output: bool,
    pub rotation: u32,
    pub aspect_override: Option<f32>,
    pub audio_gain: f32,
    /// Frames en los que el núcleo pidió repetir la imagen anterior.
    pub duplicate_frames: u32,
    /// Contexto OpenGL, si el núcleo dibuja por GPU.
    pub gpu: Option<GpuContext>,
    /// El núcleo cambió de frecuencia o de resolución (p. ej. PAL ↔ NTSC).
    pub av_change: Option<retro_system_av_info>,
    /// El núcleo pidió cerrar la partida.
    pub shutdown: bool,
    pub audio: Option<AudioStreamOwner>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            frame: Vec::new(),
            scratch: Vec::new(),
            frame_size: None,
            rgba_output: false,
            rotation: 0,
            aspect_override: None,
            audio_gain: 1.0,
            duplicate_frames: 0,
            gpu: None,
            av_change: None,
            shutdown: false,
            audio: None,
        }
    }
}

impl Shared {
    fn ensure_gpu_size(&mut self, geometry: &retro_game_geometry) {
        let width = geometry.max_width.max(geometry.base_width);
        let height = geometry.max_height.max(geometry.base_height);
        if let Some(gpu) = self.gpu.as_mut()
            && let Err(error) = gpu.ensure_size(width, height)
        {
            tracing::error!("{error:#}");
        }
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("frame_size", &self.frame_size)
            .finish_non_exhaustive()
    }
}

pub struct RunnerFrontend {
    shared: Rc<RefCell<Shared>>,
    ports: Arc<Ports>,
    sdl: sdl3::Sdl,
    audio_bytes: Vec<u8>,
}

impl RunnerFrontend {
    pub fn new(shared: Rc<RefCell<Shared>>, ports: Arc<Ports>, sdl: sdl3::Sdl) -> Self {
        Self {
            shared,
            ports,
            sdl,
            audio_bytes: Vec::with_capacity(16 * 1024),
        }
    }
}

impl std::fmt::Debug for RunnerFrontend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerFrontend")
            .field("shared", &self.shared)
            .finish_non_exhaustive()
    }
}

impl Frontend for RunnerFrontend {
    fn video_frame(&mut self, frame: VideoFrame<'_>) {
        let mut shared = self.shared.borrow_mut();
        let (data, width, height, pitch, format) =
            match frame {
                VideoFrame::Software {
                    data,
                    width,
                    height,
                    pitch,
                    format,
                } => (data, width, height, pitch, format),
                VideoFrame::Hardware { width, height } => {
                    let shared = &mut *shared;
                    if let Some(size) = shared.gpu.as_mut().and_then(|g| {
                        g.capture(width, height, !shared.rgba_output, &mut shared.frame)
                    }) {
                        shared.frame_size = Some(size);
                    }
                    return;
                }
                VideoFrame::Duplicate => {
                    let shared = &mut *shared;
                    shared.duplicate_frames += 1;
                    if let Some(size) = shared
                        .gpu
                        .as_mut()
                        .and_then(|g| g.finish_pending(&mut shared.frame))
                    {
                        shared.frame_size = Some(size);
                    }
                    return;
                }
            };
        let rgba = shared.rgba_output;
        let rot = shared.rotation & 3;
        let row_out = width as usize * 4;
        if rot == 0 {
            shared.frame.resize(row_out * height as usize, 0);
            for (y, out_row) in shared.frame.chunks_exact_mut(row_out).enumerate() {
                let in_row = &data[y * pitch..];
                convert_row(format, in_row, out_row, width as usize, rgba);
            }
            shared.frame_size = Some((width, height));
        } else {
            let shared = &mut *shared;
            shared.scratch.resize(row_out * height as usize, 0);
            for (y, out_row) in shared.scratch.chunks_exact_mut(row_out).enumerate() {
                let in_row = &data[y * pitch..];
                convert_row(format, in_row, out_row, width as usize, rgba);
            }
            let (out_w, out_h) = if rot == 1 || rot == 3 {
                (height, width)
            } else {
                (width, height)
            };
            shared.frame.resize(out_w as usize * out_h as usize * 4, 0);
            rotate_pixels_32(
                &shared.scratch,
                width as usize,
                height as usize,
                &mut shared.frame,
                rot,
            );
            shared.frame_size = Some((out_w, out_h));
        }
    }

    fn hw_render(&mut self, callback: &mut retro_hw_render_callback) -> bool {
        let created = self
            .sdl
            .video()
            .map_err(anyhow::Error::from)
            .and_then(|video| GpuContext::create(&video, callback));
        match created {
            Ok(gpu) => {
                self.shared.borrow_mut().gpu = Some(gpu);
                true
            }
            // El núcleo probará con otro contexto o dibujará por CPU.
            Err(error) => {
                tracing::warn!("contexto gráfico rechazado: {error:#}");
                false
            }
        }
    }

    fn hw_prepare(&mut self, geometry: &retro_game_geometry) {
        self.shared.borrow_mut().ensure_gpu_size(geometry);
    }

    fn shutdown(&mut self) {
        self.shared.borrow_mut().shutdown = true;
    }

    fn av_info_changed(&mut self, info: &retro_system_av_info) {
        // Antes del próximo frame, que ya puede venir al tamaño nuevo.
        let mut shared = self.shared.borrow_mut();
        shared.ensure_gpu_size(&info.geometry);
        shared.av_change = Some(*info);
        drop(shared);
        self.set_geometry(&info.geometry);
    }

    fn set_rotation(&mut self, rotation: u32) {
        self.shared.borrow_mut().rotation = rotation & 3;
    }

    fn set_geometry(&mut self, geometry: &retro_game_geometry) {
        let mut shared = self.shared.borrow_mut();
        if geometry.aspect_ratio > 0.1 {
            shared.aspect_override = Some(geometry.aspect_ratio);
        } else if geometry.base_height > 0 && geometry.base_width > 0 {
            shared.aspect_override = Some(geometry.base_width as f32 / geometry.base_height as f32);
        }
    }

    fn audio_batch(&mut self, interleaved: &[i16]) {
        let shared = self.shared.borrow();
        let Some(stream) = shared.audio.as_ref() else {
            return;
        };
        let gain = shared.audio_gain;
        self.audio_bytes.clear();
        if gain <= 0.001 {
            self.audio_bytes.resize(interleaved.len() * 2, 0);
        } else if (gain - 1.0).abs() < 0.005 {
            self.audio_bytes
                .extend(interleaved.iter().flat_map(|s| s.to_le_bytes()));
        } else {
            self.audio_bytes.extend(interleaved.iter().flat_map(|&s| {
                let scaled =
                    (f32::from(s) * gain).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
                scaled.to_le_bytes()
            }));
        }
        if let Err(error) = stream.put_data(&self.audio_bytes) {
            tracing::warn!(%error, "audio descartado");
        }
    }

    fn input(&self) -> Arc<dyn InputSource> {
        self.ports.clone()
    }
}

/// Normaliza a RGBA8 (si `rgba_output`) o a XRGB8888/BGRA (para SDL directo).
fn convert_row(
    format: PixelFormat,
    input: &[u8],
    output: &mut [u8],
    width: usize,
    rgba_output: bool,
) {
    match format {
        PixelFormat::Xrgb8888 => {
            if !rgba_output {
                output.copy_from_slice(&input[..width * 4]);
            } else {
                for (px, out) in input
                    .chunks_exact(4)
                    .take(width)
                    .zip(output.chunks_exact_mut(4))
                {
                    out.copy_from_slice(&[px[2], px[1], px[0], 0xff]);
                }
            }
        }
        PixelFormat::Rgb565 | PixelFormat::Xrgb1555 => {
            for (px, out) in input
                .chunks_exact(2)
                .take(width)
                .zip(output.chunks_exact_mut(4))
            {
                let v = u16::from_le_bytes([px[0], px[1]]);
                let (r, g, b) = if format == PixelFormat::Rgb565 {
                    let r5 = (v >> 11) & 0x1f;
                    let g6 = (v >> 5) & 0x3f;
                    let b5 = v & 0x1f;
                    (
                        ((r5 << 3) | (r5 >> 2)) as u8,
                        ((g6 << 2) | (g6 >> 4)) as u8,
                        ((b5 << 3) | (b5 >> 2)) as u8,
                    )
                } else {
                    let r5 = (v >> 10) & 0x1f;
                    let g5 = (v >> 5) & 0x1f;
                    let b5 = v & 0x1f;
                    (
                        ((r5 << 3) | (r5 >> 2)) as u8,
                        ((g5 << 3) | (g5 >> 2)) as u8,
                        ((b5 << 3) | (b5 >> 2)) as u8,
                    )
                };
                if rgba_output {
                    out.copy_from_slice(&[r, g, b, 0xff]);
                } else {
                    out.copy_from_slice(&[b, g, r, 0xff]);
                }
            }
        }
    }
}

/// Rota un buffer de píxeles de 4 bytes según la convención de libretro (`1`=90° CCW, `2`=180°, `3`=270° CCW).
fn rotate_pixels_32(src: &[u8], w: usize, h: usize, dst: &mut [u8], rot: u32) {
    let dst_w = if rot == 1 || rot == 3 { h } else { w };
    for y in 0..h {
        for x in 0..w {
            let src_idx = (y * w + x) * 4;
            let (dx, dy) = match rot {
                1 => (y, w - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (h - 1 - y, x),
                _ => (x, y),
            };
            let dst_idx = (dy * dst_w + dx) * 4;
            dst[dst_idx..dst_idx + 4].copy_from_slice(&src[src_idx..src_idx + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rotate_pixels_32;

    #[test]
    fn rotates_2x3_frame_in_all_orientations() {
        // Fila 0: [1, 2], Fila 1: [3, 4], Fila 2: [5, 6]
        let src: Vec<u8> = [1u8, 2, 3, 4, 5, 6]
            .into_iter()
            .flat_map(|v| [v, 0, 0, 255])
            .collect();

        // 90° CCW -> 3x2: [(0,0)=2, (1,0)=4, (2,0)=6; (0,1)=1, (1,1)=3, (2,1)=5]
        let mut r90 = vec![0u8; 24];
        rotate_pixels_32(&src, 2, 3, &mut r90, 1);
        let ids90: Vec<u8> = r90.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(ids90, [2, 4, 6, 1, 3, 5]);

        // 180° -> 2x3: [6, 5, 4, 3, 2, 1]
        let mut r180 = vec![0u8; 24];
        rotate_pixels_32(&src, 2, 3, &mut r180, 2);
        let ids180: Vec<u8> = r180.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(ids180, [6, 5, 4, 3, 2, 1]);

        // 270° CCW -> 3x2: [(0,0)=5, (1,0)=3, (2,0)=1; (0,1)=6, (1,1)=4, (2,1)=2]
        let mut r270 = vec![0u8; 24];
        rotate_pixels_32(&src, 2, 3, &mut r270, 3);
        let ids270: Vec<u8> = r270.chunks_exact(4).map(|p| p[0]).collect();
        assert_eq!(ids270, [5, 3, 1, 6, 4, 2]);
    }
}
