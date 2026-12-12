//! Review and monitor installation on the exact Docker target that was scanned.

mod backend;
mod dialog_progress;
mod dialog_review;

use super::{dialog, dialog_style, focus_button, panel, primary, theme};
use crate::config::SshRemoteHost;
use backend::{Facts, Mode, Plan, Progress, Target};
use egui::Ui;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use zeroize::{Zeroize, Zeroizing};

const OUTPUT_LIMIT: usize = 24 * 1024;

#[derive(Default)]
pub(super) struct Installer {
    binding: String,
    scan: Option<Scan>,
    facts: Option<Result<Facts, String>>,
    mode: Mode,
    review: bool,
    password: Zeroizing<String>,
    run: Option<Run>,
}

struct Scan {
    result: mpsc::Receiver<Result<Facts, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

enum Event {
    Progress(Progress),
    Finished(Result<(), String>),
}

struct Run {
    binding: String,
    target: String,
    events: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>,
    step: usize,
    total: usize,
    mode: Mode,
    title: &'static str,
    output: String,
    result: Option<Result<(), String>>,
}

impl Installer {
    pub(super) fn close_review(&mut self) {
        self.scan = None;
        self.review = false;
        self.password.zeroize();
    }

    pub(super) fn render(
        &mut self,
        ui: &mut Ui,
        binding: &str,
        host: Option<&SshRemoteHost>,
        offer: bool,
    ) -> bool {
        if self.binding != binding {
            self.close_review();
            self.facts = None;
            self.mode = Mode::Engine;
            self.binding = binding.to_owned();
        }
        let mut refresh = false;
        if let Some(run) = &mut self.run {
            refresh = run.poll() && run.binding == binding;
            if run.render(ui) {
                self.run = None;
                self.facts = None;
            }
        }
        if !offer || refresh {
            self.close_review();
            return refresh;
        }
        if self.run.is_some() {
            return refresh;
        }

        let target = Target::new(host);
        if let Some(scan) = &self.scan {
            match scan.result.try_recv() {
                Ok(result) => self.facts = Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.facts = Some(Err("The OS scan stopped unexpectedly.".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if self.facts.is_some() {
                self.scan = None;
            }
        }
        if self.scan.is_none() && self.facts.is_none() {
            self.scan = Some(start_scan(ui, target.clone()));
        }
        let p = theme(ui);
        let mut rescan = false;
        panel(ui, |ui| match &self.facts {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Scanning the selected target’s OS…");
                });
            }
            Some(Err(error)) => {
                ui.colored_label(p.warning, error);
                rescan = ui.button("Scan again").clicked();
            }
            Some(Ok(facts)) => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(if facts.name.is_empty() {
                        &facts.id
                    } else {
                        &facts.name
                    });
                    if !facts.version.is_empty() {
                        ui.colored_label(p.text_muted, &facts.version);
                    }
                    if !facts.arch.is_empty() {
                        ui.colored_label(p.text_muted, &facts.arch);
                    }
                    if !facts.manager.is_empty() {
                        ui.colored_label(p.text_muted, &facts.manager);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let engine = if facts.windows {
                        "Docker Desktop"
                    } else {
                        "Docker Engine"
                    };
                    super::detail_tab(ui, &mut self.mode, Mode::Engine, engine);
                    super::detail_tab(ui, &mut self.mode, Mode::Cli, "CLI only");
                });
                ui.horizontal_wrapped(|ui| {
                    match Plan::build(facts, self.mode, host.is_some()) {
                        Ok(plan) => {
                            ui.colored_label(p.text_muted, plan.method);
                            if ui.add(focus_button(primary(ui, plan.action))).clicked() {
                                self.review = true;
                            }
                        }
                        Err(reason) => {
                            ui.colored_label(p.warning, reason);
                            if facts.installed && (!facts.windows || host.is_none()) {
                                refresh |= ui.button("Refresh Docker").clicked();
                            }
                        }
                    }
                    rescan = ui.button("Scan again").clicked();
                    ui.hyperlink_to(
                        "Manual installation",
                        if facts.windows {
                            "https://docs.docker.com/desktop/setup/install/windows-install/"
                        } else {
                            "https://docs.docker.com/engine/install/"
                        },
                    );
                });
                if facts.windows && host.is_some() {
                    ui.colored_label(
                        p.text_muted,
                        "Docker management over SSH requires a Linux host with a Unix socket.",
                    );
                }
            }
        });
        if rescan {
            self.close_review();
            self.facts = None;
            self.scan = Some(start_scan(ui, target));
            return refresh;
        }

        if self.review {
            self.review_plan(ui, binding, host, target);
        }
        refresh
    }
}

fn start_scan(ui: &Ui, target: Target) -> Scan {
    let ctx = ui.ctx().clone();
    let (send, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("docker-install-os-scan".into())
        .spawn(move || {
            let _ = send.send(backend::scan(&target, &flag));
            ctx.request_repaint();
        });
    if worker.is_err() {
        ui.ctx().request_repaint();
    }
    Scan { result, cancel }
}

fn start_install(
    ui: &Ui,
    binding: &str,
    name: &str,
    target: Target,
    facts: Facts,
    plan: Plan,
    password: Zeroizing<String>,
) -> Run {
    let ctx = ui.ctx().clone();
    let total = plan.count();
    let mode = plan.mode;
    let (send, events) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let worker = std::thread::Builder::new()
        .name("docker-install".into())
        .spawn(move || {
            let result = backend::install(&target, &facts, &plan, password, &flag, |progress| {
                let _ = send.send(Event::Progress(progress));
                ctx.request_repaint();
            });
            let _ = send.send(Event::Finished(result));
            ctx.request_repaint();
        });
    if worker.is_err() {
        ui.ctx().request_repaint();
    }
    Run {
        binding: binding.into(),
        target: name.into(),
        events,
        cancel,
        step: 0,
        total,
        mode,
        title: "Verifying the target",
        output: String::new(),
        result: None,
    }
}

impl Run {
    fn poll(&mut self) -> bool {
        if self.result.is_some() {
            return false;
        }
        loop {
            match self.events.try_recv() {
                Ok(Event::Progress(Progress::Step(step, title))) => {
                    self.step = step;
                    self.title = title;
                    self.output
                        .push_str(&format!("\n[{step}/{}] {title}\n", self.total));
                }
                Ok(Event::Progress(Progress::Output(line))) => self.output.push_str(&line),
                Ok(Event::Finished(result)) => {
                    let succeeded = result.is_ok();
                    self.result = Some(result);
                    return succeeded;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err(
                        "The installer stopped unexpectedly. Scan the target before retrying."
                            .into(),
                    ));
                    break;
                }
            }
            let cutoff = self.output.len().saturating_sub(OUTPUT_LIMIT);
            self.output.drain(..self.output.ceil_char_boundary(cutoff));
        }
        false
    }
}

#[test]
fn closing_setup_cancels_pending_scan_and_discards_late_results() {
    let (send, result) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut installer = Installer {
        scan: Some(Scan { result, cancel: cancel.clone() }),
        ..Default::default()
    };
    installer.close_review();
    assert!(cancel.load(Ordering::Acquire));
    assert!(send.send(Err("late".into())).is_err());
}
