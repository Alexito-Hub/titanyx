use std::sync::Arc;

use titanyx_ipc::{FromRunner, ToRunner};
use crossbeam_channel::Receiver;
use interprocess::local_socket::{Stream, prelude::*};

/// Canal de control con el launcher. Un hilo lee del socket y reenvía al
/// bucle principal por un canal: el bucle nunca se bloquea en E/S.
#[derive(Debug)]
pub struct Control {
    stream: Arc<Stream>,
    inbox: Receiver<ToRunner>,
}

impl Control {
    pub fn send(&self, message: &FromRunner) {
        // Solo el hilo principal escribe; el hilo `ipc-reader` solo lee.
        if let Err(error) = titanyx_ipc::send(&mut &*self.stream, message) {
            tracing::warn!(%error, "no se pudo notificar al launcher");
        }
    }

    pub fn try_recv(&self) -> Option<ToRunner> {
        self.inbox.try_recv().ok()
    }
}

/// `None` si se ejecuta sin launcher (útil para depurar un núcleo a mano).
pub fn connect(socket_name: &str) -> Option<Control> {
    let name = titanyx_ipc::socket_name(socket_name).ok()?;
    let stream = match Stream::connect(name) {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(%error, "sin launcher: modo independiente");
            return None;
        }
    };
    let stream = Arc::new(stream);
    let reader = stream.clone();
    let (tx, inbox) = crossbeam_channel::bounded(32);
    std::thread::Builder::new()
        .name("ipc-reader".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let mut buffer = Vec::new();
            while let Ok(message) = titanyx_ipc::receive::<ToRunner>(&mut &*reader, &mut buffer) {
                if tx.send(message).is_err() {
                    break;
                }
            }
            let _ = tx.send(ToRunner::Quit);
        })
        .ok()?;
    Some(Control { stream, inbox })
}
