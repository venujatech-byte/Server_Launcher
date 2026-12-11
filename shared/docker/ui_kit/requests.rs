//! Dispatch bounded Docker reads and deliver their results to the UI.

use crate::docker::Engine;
use egui::Ui;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(in crate::docker) fn poll<T>(slot: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = match slot.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err("Docker request disconnected.".into()),
    };
    *slot = None;
    Some(result)
}

pub(in crate::docker) fn spawn<T: Send + 'static>(
    ui: &Ui,
    engine: &Engine,
    run: impl FnOnce(Engine) -> Result<T, String> + Send + 'static,
) -> Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    let engine = engine.clone();
    let context = ui.ctx().clone();
    let worker = std::thread::Builder::new()
        .name("docker-containers".into())
        .spawn(move || {
            let _ = tx.send(run(engine));
            context.request_repaint();
        });
    if worker.is_err() {
        ui.ctx().request_repaint();
    }
    rx
}
