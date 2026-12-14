//! Debug-only repaint samples. Never wake the event loop to take a measurement.
use super::{LauncherApp, SettingsTab, SidebarTab};
use std::{io::Write, sync::LazyLock, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct View {
    tab: SidebarTab,
    settings: Option<SettingsTab>,
    minimized: Option<bool>,
}

pub(super) fn sample(app: &LauncherApp, ctx: &egui::Context) {
    static ENABLED: LazyLock<bool> = LazyLock::new(|| std::env::var("SL_FRAME_TRACE").as_deref() == Ok("1"));
    // egui 0.29 counts passes, not frames. Don't count repeated layout passes.
    if !*ENABLED || ctx.output(|o| o.num_completed_passes != 0) {
        return;
    }
    let view = View {
        tab: app.active_sidebar_tab,
        settings: app.settings_modal_open.then_some(app.settings_active_tab),
        minimized: ctx.input(|i| i.viewport().minimized),
    };
    let now = Instant::now();
    let sample = ctx.data_mut(|data| {
        let start = (view, now, 0_u64);
        let state = data.get_temp_mut_or(egui::Id::new("sl-frame"), start);
        if state.0 != view {
            *state = start;
        }
        let seconds = now.duration_since(state.1).as_secs_f64();
        if seconds < 1.0 {
            state.2 += 1;
            return None;
        }
        let fps = state.2 as f64 / seconds;
        *state = (view, now, 1);
        Some((seconds, fps))
    });
    if let Some((seconds, fps)) = sample {
        let _ = writeln!(std::io::stderr(), "[sl-frame] {view:?} elapsed={seconds:.3}s fps={fps:.2}");
    }
}
