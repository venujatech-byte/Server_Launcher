//! Per-viewer diagnostics, not benchmarks. Each viewer has its own process.
use std::{
    cell::Cell,
    io::Write,
    sync::{atomic::{AtomicU64, Ordering::Relaxed}, OnceLock},
    time::Instant,
};

static DECODE: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

pub(super) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("SL_RD_STATS").as_deref() == Ok("1"))
}

pub(super) fn bytes(n: usize) {
    if enabled() {
        BYTES.fetch_add(n as u64, Relaxed);
    }
}

pub(super) fn decode_started() -> Option<Instant> {
    enabled().then(Instant::now)
}

pub(super) fn decoded(start: Option<Instant>) {
    if let Some(start) = start {
        DECODE.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
    }
}

pub(super) struct Frame {
    start: Instant,
    pixels: usize,
}

pub(super) fn frame(pixels: impl FnOnce() -> usize) -> Option<Frame> {
    enabled().then(|| Frame { start: Instant::now(), pixels: pixels() })
}

impl Drop for Frame {
    fn drop(&mut self) {
        thread_local! {
            static SAMPLE: Cell<(Instant, usize, usize, u64)> = Cell::new((Instant::now(), 0, 0, 0));
        }
        SAMPLE.with(|sample| {
            let (start, frames, pixels, ui) = sample.get();
            let frames = frames + usize::from(self.pixels != 0);
            let pixels = pixels + self.pixels;
            let ui = ui + self.start.elapsed().as_nanos() as u64;
            let seconds = start.elapsed().as_secs_f64();
            if seconds < 1.0 {
                sample.set((start, frames, pixels, ui));
                return;
            }
            let fps = frames as f64 / seconds;
            let rx = BYTES.swap(0, Relaxed) as f64 / seconds;
            let decode = DECODE.swap(0, Relaxed) as f64 / 1e6;
            let ui = ui as f64 / 1e6;
            let _ = writeln!(std::io::stderr(), "[SL_RD] seconds={seconds:.3} frames={frames} fps={fps:.1} rx_Bps={rx:.0} update_ms={decode:.3} dirty_pixels={pixels} ui_copy_ms={ui:.3}");
            sample.set((Instant::now(), 0, 0, 0));
        });
    }
}
