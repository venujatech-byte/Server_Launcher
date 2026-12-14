//! Debug routing totals only. Never emit key codes, text, window IDs or per-key timestamps.
//! The hook only increments atomics; all logging happens on the viewer thread.
use std::sync::{atomic::{AtomicUsize, Ordering::Relaxed}, OnceLock};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) enum Route { Busy, Unfocused, Window, Unmapped, Hook, Queued, Full, Closed, Missing, NoScan }
static COUNTS: [AtomicUsize; 10] = [const { AtomicUsize::new(0) }; 10];
static ENABLED: OnceLock<bool> = OnceLock::new();

pub(super) fn count(route: Route) {
    if ENABLED.get() == Some(&true) {
        COUNTS[route as usize].fetch_add(1, Relaxed);
    }
}

pub(super) fn report(ctx: &egui::Context, focused: bool, capture: bool, system_keys: bool, status: &'static str) {
    if !*ENABLED.get_or_init(|| std::env::var("SL_RD_KEYLOG").as_deref() == Ok("1")) {
        return;
    }
    let egui = ctx.input(|input| input.events.iter().filter(|event| matches!(
        event, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Ime(_)
    )).count());
    thread_local! {
        static LAST: std::cell::Cell<Option<(Instant, usize)>> = const { std::cell::Cell::new(None) };
    }
    LAST.with(|last| {
        let (then, pending) = last.get().unwrap_or((Instant::now(), 0));
        if last.get().is_some() && then.elapsed().as_secs() == 0 {
            last.set(Some((then, pending + egui)));
            return;
        }
        last.set(Some((Instant::now(), 0)));
        let [busy, unfocused, window, unmapped, hook, queued, full, closed, missing, no_scan] =
            COUNTS.each_ref().map(|n| n.swap(0, Relaxed));
        let egui = pending + egui;
        eprintln!("[SL_RD] keyboard focused={focused} capture={capture} system={system_keys} hook={status} busy={busy} other_window={unfocused} passthrough={window} unmapped={unmapped} native={hook} egui={egui} queued={queued} full={full} closed={closed} missing={missing} no_scan={no_scan}");
    });
}
