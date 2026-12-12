//! Dispatch bounded Docker reads and deliver their results to the UI.

use crate::docker::Engine;
use egui::Ui;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

pub(in crate::docker) struct Read<T> {
    receiver: Receiver<Result<T, String>>,
    canceled: Arc<AtomicBool>,
}

impl<T: Send + 'static> Read<T> {
    #[cfg(test)]
    pub(in crate::docker) fn from_receiver(receiver: Receiver<Result<T, String>>) -> Self {
        Self { receiver, canceled: Arc::default() }
    }

    #[cfg(test)]
    pub(in crate::docker) fn cancellation_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.canceled)
    }

    pub(in crate::docker) fn start(
        ui: &Ui,
        engine: &Engine,
        run: impl FnOnce(Engine, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let canceled = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&canceled);
        let receiver = spawn(ui, engine, move |engine| run(engine, &worker));
        Self { receiver, canceled }
    }

    pub(in crate::docker) fn launch(
        ctx: &egui::Context, name: &str,
        run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (send, receiver) = mpsc::sync_channel(1);
        let canceled = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&canceled);
        let ctx = ctx.clone();
        std::thread::Builder::new().name(name.into()).spawn(move || {
            if send.send(run(&worker)).is_ok() {
                ctx.request_repaint();
            }
        }).map_err(|error| error.to_string())?;
        Ok(Self { receiver, canceled })
    }

    pub(in crate::docker) fn poll(slot: &mut Option<Self>) -> Option<Result<T, String>> {
        Self::poll_with(slot, DISCONNECTED)
    }

    pub(in crate::docker) fn poll_with(
        slot: &mut Option<Self>, disconnected: &str,
    ) -> Option<Result<T, String>> {
        let result = poll_channel(&slot.as_ref()?.receiver, disconnected)?;
        *slot = None;
        Some(result)
    }
}

impl<T> Drop for Read<T> {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

pub(in crate::docker) fn poll<T>(slot: &mut Option<Receiver<Result<T, String>>>) -> Option<Result<T, String>> {
    let result = poll_channel(slot.as_ref()?, DISCONNECTED)?;
    *slot = None;
    Some(result)
}

const DISCONNECTED: &str = "Docker request disconnected.";

fn poll_channel<T>(receiver: &Receiver<Result<T, String>>, disconnected: &str) -> Option<Result<T, String>> {
    match receiver.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(disconnected.into())),
    }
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
            if tx.send(run(engine)).is_ok() {
                context.request_repaint();
            }
        });
    if worker.is_err() {
        ui.ctx().request_repaint();
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_a_read_signals_cancellation_and_discards_the_result() {
        let (sender, receiver) = mpsc::channel::<Result<(), String>>();
        let read = Read::from_receiver(receiver);
        let canceled = Arc::clone(&read.canceled);
        drop(read);
        assert!(canceled.load(Ordering::Acquire));
        assert!(sender.send(Ok(())).is_err());
    }
}
