//! Vigilante de cuelgues: si el bucle principal deja de completar frames
//! (normalmente porque `retro_run` no devuelve el control), lo deja escrito
//! en el registro junto con lo último que dijo el núcleo, y anota cuándo se
//! recupera. No mata el proceso: solo diagnostica.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Sin frames durante este tiempo (y sin pausa) = bloqueo.
const STALL_AFTER: Duration = Duration::from_secs(3);
const CHECK_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub struct Heartbeat {
    start: Instant,
    last_beat_ms: AtomicU64,
    /// En pausa o en un estado sin frames legítimo: no cuenta como bloqueo.
    idle: AtomicBool,
}

impl Heartbeat {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            start: Instant::now(),
            last_beat_ms: AtomicU64::new(0),
            idle: AtomicBool::new(false),
        })
    }

    /// Llamar tras cada frame completado.
    pub fn beat(&self) {
        self.last_beat_ms
            .store(self.start.elapsed().as_millis() as u64, Ordering::Relaxed);
    }

    pub fn set_idle(&self, idle: bool) {
        self.idle.store(idle, Ordering::Relaxed);
        self.beat();
    }

    fn since_last_beat(&self) -> Duration {
        let now = self.start.elapsed().as_millis() as u64;
        Duration::from_millis(now.saturating_sub(self.last_beat_ms.load(Ordering::Relaxed)))
    }
}

pub fn spawn(heartbeat: Arc<Heartbeat>, core_name: String) {
    let result = std::thread::Builder::new().name("vigilante".into()).stack_size(64 * 1024).spawn(move || {
        let mut stalled_since: Option<Duration> = None;
        loop {
            std::thread::sleep(CHECK_EVERY);
            let silent = heartbeat.since_last_beat();
            let idle = heartbeat.idle.load(Ordering::Relaxed);
            match stalled_since {
                None if !idle && silent >= STALL_AFTER => {
                    tracing::warn!(
                        núcleo = %core_name,
                        segundos = silent.as_secs_f32(),
                        "el juego no avanza: el núcleo no devuelve el control (posible cuelgue de la emulación)"
                    );
                    for line in titanyx_libretro::recent_core_logs().iter().rev().take(12).rev() {
                        tracing::warn!(target: "nucleo", "{line}");
                    }
                    stalled_since = Some(silent);
                }
                Some(_) if silent < CHECK_EVERY * 2 => {
                    tracing::info!("el juego vuelve a avanzar");
                    stalled_since = None;
                }
                _ => {}
            }
        }
    });
    if let Err(error) = result {
        tracing::warn!(%error, "no se pudo iniciar el vigilante de cuelgues");
    }
}
