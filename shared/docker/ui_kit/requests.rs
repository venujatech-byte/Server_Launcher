//! Dispatch bounded Docker reads and deliver their results to the UI.

use crate::docker::Engine;
use egui::Ui;
use std::time::{Duration, Instant};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};

// An explicit invalidation clears the timestamp and bypasses event throttling.
pub(in crate::docker) fn refresh_due(
    ui: &Ui, last: &mut Option<(Instant, u64)>, revision: u64, interval: Duration,
) -> bool {
    if let Some((started, previous)) = *last {
        if revision == previous {
            return false;
        }
        let wait = interval.saturating_sub(started.elapsed());
        if !wait.is_zero() {
            ui.ctx().request_repaint_after(wait);
            return false;
        }
    }
    *last = Some((Instant::now(), revision));
    true
}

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
        let engine = engine.clone();
        let (read, started) = Self::spawn(ui.ctx(), "docker-containers", move |cancel| run(engine, cancel));
        if started.is_err() {
            ui.ctx().request_repaint();
        }
        read
    }

    pub(in crate::docker) fn launch(
        ctx: &egui::Context, name: &str,
        run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (read, started) = Self::spawn(ctx, name, run);
        started.map(|_| read).map_err(|error| error.to_string())
    }

    fn spawn(
        ctx: &egui::Context, name: &str,
        run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> (Self, std::io::Result<()>) {
        let (send, receiver) = mpsc::sync_channel(1);
        let canceled = Arc::new(AtomicBool::new(false));
        let worker = Arc::clone(&canceled);
        let ctx = ctx.clone();
        let started = std::thread::Builder::new().name(name.into()).spawn(move || {
            if send.send(run(&worker)).is_ok() {
                ctx.request_repaint();
            }
        });
        (Self { receiver, canceled }, started.map(drop))
    }

    /// A failed refresh leaves the previous inventory and its filtered indexes intact.
    pub(in crate::docker) fn poll_inventory<F: Copy + PartialEq>(
        slot: &mut Option<Self>, error: &mut Option<String>, visible: &mut super::FilteredIndex<F>,
    ) -> Option<T> {
        match Self::poll(slot)? {
            Ok(rows) => {
                *error = None;
                visible.invalidate();
                Some(rows)
            }
            Err(message) => {
                *error = Some(message);
                None
            }
        }
    }

    pub(in crate::docker) fn poll(slot: &mut Option<Self>) -> Option<Result<T, String>> {
        Self::poll_with(slot, DISCONNECTED)
    }

    pub(in crate::docker) fn poll_with(
        slot: &mut Option<Self>, disconnected: &str,
    ) -> Option<Result<T, String>> {
        let result = match slot.as_ref()?.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(disconnected.into()),
        };
        *slot = None;
        Some(result)
    }
}

impl<T> Drop for Read<T> {
    fn drop(&mut self) {
        self.canceled.store(true, Ordering::Release);
    }
}

const DISCONNECTED: &str = "Docker request disconnected.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delayed_revision_is_not_consumed_before_dispatch() {
        egui::__run_test_ui(|ui| {
            let mut last = None;
            let interval = Duration::from_secs(60);
            assert!(refresh_due(ui, &mut last, 1, interval));
            assert!(!refresh_due(ui, &mut last, 2, interval));
            assert!(refresh_due(ui, &mut last, 2, Duration::ZERO));
            assert!(!refresh_due(ui, &mut last, 2, Duration::ZERO));
        });
    }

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
