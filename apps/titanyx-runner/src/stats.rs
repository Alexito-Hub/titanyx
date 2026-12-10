//! Métricas del bucle de emulación, registradas cada 5 s y al salir:
//! fps reales, coste de `retro_run` + conversión, y nivel de la cola de audio.
//! Sin asignaciones: solo contadores.

use std::time::{Duration, Instant};

const REPORT_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct FrameStats {
    target_fps: f64,
    window_start: Instant,
    frames: u32,
    work_total: Duration,
    work_max: Duration,
    audio_ms_min: f64,
    audio_ms_max: f64,
    /// Frames en que el núcleo repitió la imagen: si son casi todos durante
    /// mucho rato, el juego está «congelado» aunque la emulación siga.
    duplicates: u32,
    /// Frames por GPU que este runner no muestra.
    hardware: u32,
}

impl FrameStats {
    pub fn new(target_fps: f64) -> Self {
        Self {
            target_fps,
            window_start: Instant::now(),
            frames: 0,
            work_total: Duration::ZERO,
            work_max: Duration::ZERO,
            audio_ms_min: f64::MAX,
            audio_ms_max: 0.0,
            duplicates: 0,
            hardware: 0,
        }
    }

    /// `queued_bytes`: bytes pendientes en el stream de SDL (s16 estéreo).
    pub fn frame_done(&mut self, work: Duration, queued_bytes: i32, sample_rate: f64, duplicates: u32, hardware: u32) {
        self.frames += 1;
        self.duplicates += duplicates;
        self.hardware += hardware;
        self.work_total += work;
        self.work_max = self.work_max.max(work);
        let audio_ms = f64::from(queued_bytes) / (sample_rate * 4.0) * 1000.0;
        self.audio_ms_min = self.audio_ms_min.min(audio_ms);
        self.audio_ms_max = self.audio_ms_max.max(audio_ms);
        if self.window_start.elapsed() >= REPORT_EVERY {
            self.report();
        }
    }

    pub fn report(&mut self) {
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if self.frames == 0 || elapsed == 0.0 {
            return;
        }
        let fps = f64::from(self.frames) / elapsed;
        let work_avg = self.work_total.as_secs_f64() * 1000.0 / f64::from(self.frames);
        tracing::info!(
            fps = format_args!("{fps:.2}/{:.2}", self.target_fps),
            frame_ms_avg = format_args!("{work_avg:.3}"),
            frame_ms_max = format_args!("{:.3}", self.work_max.as_secs_f64() * 1000.0),
            audio_cola_ms = format_args!("{:.0}..{:.0}", self.audio_ms_min, self.audio_ms_max),
            frames_repetidos = self.duplicates,
            "rendimiento"
        );
        if self.hardware > 0 {
            tracing::warn!(frames = self.hardware, "el núcleo dibuja por GPU y este runner aún no lo muestra: la imagen no cambia");
        }
        *self = Self::new(self.target_fps);
    }
}
