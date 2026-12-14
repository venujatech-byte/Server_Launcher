// Only hide a listener when its PID belongs to a managed process tree, never just its configured port.
fn listener_is_managed(
    listener: &crate::scanner::ListenerInfo,
    managed_pids: &BTreeSet<u32>,
    sys: &System,
) -> bool {
    if managed_pids.is_empty() {
        return false;
    }
    let Some(mut pid) = listener.pid else {
        return false;
    };
    // Use the existing process cache; scrolling must not query the OS for each row.
    for _ in 0..=sys.processes().len() {
        if managed_pids.contains(&pid) {
            return true;
        }
        let Some(parent) = sys
            .process(sysinfo::Pid::from_u32(pid))
            .and_then(|process| process.parent())
        else {
            return false;
        };
        pid = parent.as_u32();
    }
    false
}

#[derive(Clone, Copy, PartialEq)]
struct ProcessRowLayout {
    width: u32,
    scale: u32,
    expanded: bool,
    console: bool,
    metrics: Option<(u32, u32)>,
}

#[derive(Clone, Copy)]
struct MeasuredProcessRow {
    layout: ProcessRowLayout,
    height: f32,
}

// Reuse actual heights so skipping offscreen cards does not shift the scroll position.
fn skip_measured_process_row(ui: &mut Ui, id: egui::Id, layout: ProcessRowLayout) -> bool {
    if let Some(measured) = ui
        .ctx()
        .data_mut(|data| data.get_temp::<MeasuredProcessRow>(id))
    {
        if measured.layout == layout && measured.height.is_finite() && measured.height > 0.0 {
            let rect = egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), measured.height),
            );
            if !ui.clip_rect().expand(80.0).intersects(rect) {
                ui.allocate_space(rect.size());
                return true;
            }
        }
    }
    false
}

#[derive(Clone)]
struct CachedConsoleGalley {
    fingerprint: u64,
    galley: Arc<egui::Galley>,
}

fn cached_inline_console_galley(
    ui: &Ui,
    port: u16,
    logs: &VecDeque<crate::service::LogEntry>,
    p: &crate::theme::ThemePalette,
) -> Arc<egui::Galley> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ui.available_width().to_bits().hash(&mut hasher);
    ui.ctx().pixels_per_point().to_bits().hash(&mut hasher);
    [
        p.text_muted,
        p.log_stdout,
        p.log_stderr,
        p.log_warning,
        p.log_launcher,
        p.log_stdin,
    ]
    .hash(&mut hasher);
    logs.len().hash(&mut hasher);
    for entry in logs {
        entry.timestamp.hash(&mut hasher);
        entry.text.hash(&mut hasher);
        std::mem::discriminant(&entry.kind).hash(&mut hasher);
    }
    let fingerprint = hasher.finish();
    let id = ui.make_persistent_id(("console_text_layout", port));
    if let Some(cached) = ui
        .ctx()
        .data_mut(|data| data.get_temp::<CachedConsoleGalley>(id))
    {
        if cached.fingerprint == fingerprint {
            return cached.galley;
        }
    }
    let mut job = inline_console_log_layout(logs, p);
    job.wrap.max_width = ui.available_width().max(0.0);
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    ui.ctx().data_mut(|data| {
        data.insert_temp(
            id,
            CachedConsoleGalley {
                fingerprint,
                galley: galley.clone(),
            },
        )
    });
    galley
}

fn process_detail_value(ui: &mut Ui, text: &str, color: Color32) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text).size(10.5).monospace().color(color)).truncate())
        .hover_tip(text)
}

fn render_inline_console_output(
    ui: &mut Ui,
    port: u16,
    logs: Option<&VecDeque<crate::service::LogEntry>>,
    p: &crate::theme::ThemePalette,
) -> egui::Rect {
    Frame::none().fill(p.terminal_bg).rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            // A fixed viewport keeps the surrounding list height stable as it scrolls past the console.
            ScrollArea::vertical().id_salt(("inline_console_output", port))
                .min_scrolled_height(200.0).max_height(200.0).auto_shrink([false, false])
                .drag_to_scroll(false).stick_to_bottom(true).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(logs) = logs.filter(|logs| !logs.is_empty()) {
                        // One selectable label allows copying across log-entry boundaries.
                        ui.add(egui::Label::new(cached_inline_console_galley(ui, port, logs, p)).selectable(true));
                    } else {
                        ui.label(RichText::new("No captured output yet. Run a command below or use Refresh Logs for available process logs.")
                            .size(10.5).color(p.text_muted));
                    }
                });
        }).response.rect
}

fn inline_console_log_layout(
    logs: &VecDeque<crate::service::LogEntry>,
    p: &crate::theme::ThemePalette,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (index, entry) in logs.iter().enumerate() {
        let color = match entry.kind {
            LogKind::Stderr | LogKind::Error => p.log_stderr,
            LogKind::Warning => p.log_warning,
            LogKind::Launcher => p.log_launcher,
            LogKind::Stdin => p.log_stdin,
            LogKind::Stdout => p.log_stdout,
        };
        job.append(
            &format!(
                "{}[{}] ",
                if index == 0 { "" } else { "\n" },
                entry.timestamp
            ),
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::monospace(10.5),
                color: p.text_muted,
                line_height: Some(14.0),
                ..Default::default()
            },
        );
        job.append(
            &entry.text,
            0.0,
            egui::TextFormat {
                font_id: egui::FontId::monospace(10.5),
                color,
                line_height: Some(14.0),
                ..Default::default()
            },
        );
    }
    job
}
