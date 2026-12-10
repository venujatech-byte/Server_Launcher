//! Read recent container or Compose logs and manage the follow stream.

use crate::docker::{DockerCommand, Engine};
use egui::{RichText, Ui};
use std::{
    collections::VecDeque,
    io::{self, Read},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const LIMIT: usize = 128 * 1024;

#[derive(Default)]
pub struct Logs {
    session: Option<Session>,
    auto_scroll: bool,
}

impl Logs {
    pub fn close(&mut self) {
        self.session = None;
    }

    pub fn render(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        if !crate::docker::valid_container_id(id) {
            self.close();
            ui.label("Select a container to view its logs.");
            return;
        }
        let engine = engine.clone();
        let id = id.to_owned();
        self.render_with(ui, stale, move |follow| Ok(container_logs(&engine, &id, "200", follow)));
    }

    pub(in crate::docker) fn preview(&mut self, ui: &mut Ui, engine: &Engine, id: &str, stale: bool) {
        if stale || !crate::docker::valid_container_id(id) {
            self.close();
            ui.label("Recent logs are unavailable.");
            return;
        }
        let session = self.session.get_or_insert_with(|| {
            let engine = engine.clone();
            let id = id.to_owned();
            Session::start(ui, move |_| Ok(container_logs(&engine, &id, "3", false)), false)
        });
        let (text, error, done) = {
            let mut output = session.output.lock().unwrap();
            (output.text(), output.error.clone(), output.done)
        };
        if let Some(error) = error {
            ui.colored_label(crate::docker::page::theme(ui).warning, error);
        } else if text.is_empty() {
            ui.label(if done { "No logs were returned." } else { "Loading recent logs…" });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("recent-container-logs")
                .max_height(95.0)
                .stick_to_bottom(true)
                .show(ui, |ui| crate::docker::page::code(ui, &text));
        }
    }

    pub(in crate::docker) fn render_with(
        &mut self,
        ui: &mut Ui,
        stale: bool,
        make_command: impl Fn(bool) -> Result<std::process::Command, String> + Send + Clone + 'static,
    ) {
        const STALE_MESSAGE: &str = "Waiting for the engine connection before reading logs.";
        if stale {
            ui.colored_label(crate::docker::page::theme(ui).warning, STALE_MESSAGE);
            if let Some(session) = &self.session {
                session.cancel.store(true, Ordering::Release);
            } else {
                return;
            }
        }
        if self.session.is_none() {
            self.session = Some(Session::start(ui, make_command.clone(), false));
            self.auto_scroll = true;
        }
        let session = self.session.as_ref().unwrap();
        let (text, error, done, clipped) = {
            let mut output = session.output.lock().unwrap();
            (
                output.text(),
                output.error.clone(),
                output.done,
                output.clipped,
            )
        };
        let following = session.follow && !done && !session.cancel.load(Ordering::Acquire);
        let mut restart = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!stale, egui::Button::new("Reload recent"))
                .on_disabled_hover_text(STALE_MESSAGE)
                .clicked()
            {
                restart = Some(false);
            }
            if ui
                .add_enabled(
                    !stale,
                    egui::Button::new(if following { "Stop following" } else { "Follow" }),
                )
                .on_disabled_hover_text(STALE_MESSAGE)
                .clicked()
            {
                if following {
                    session.cancel.store(true, Ordering::Release);
                } else {
                    restart = Some(true);
                }
            }
            ui.checkbox(&mut self.auto_scroll, "Auto-scroll");
            if ui
                .add_enabled(!text.is_empty(), egui::Button::new("Copy logs"))
                .clicked()
            {
                ui.ctx().copy_text(text.to_string());
            }
        });
        if let Some(follow) = restart {
            self.session = Some(Session::start(ui, make_command, follow));
        }
        if let Some(error) = error {
            ui.colored_label(crate::docker::page::theme(ui).danger, error);
        } else if text.is_empty() && !stale {
            ui.label(if done {
                "No logs were returned."
            } else {
                "Waiting for logs…"
            });
        }
        if clipped {
            ui.label(
                RichText::new("Showing the latest 128 KiB.")
                    .color(crate::docker::page::theme(ui).text_muted),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt("container-logs")
            .max_height(ui.available_height())
            .stick_to_bottom(self.auto_scroll)
            .show(ui, |ui| {
                crate::docker::page::code(ui, &text);
            });
    }
}

fn container_logs(engine: &Engine, id: &str, tail: &str, follow: bool) -> std::process::Command {
    let mut args = vec!["logs", "--tail", tail, "--timestamps"];
    if follow {
        args.push("--follow");
    }
    args.extend(["--", id]);
    engine.command(DockerCommand::new(engine.target(), "container").args(args))
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    text: Option<Arc<str>>,
    clipped: bool,
    done: bool,
    error: Option<String>,
}

impl Output {
    fn append(&mut self, bytes: &[u8]) {
        let bytes = if bytes.len() > LIMIT {
            self.clipped = true;
            &bytes[bytes.len() - LIMIT..]
        } else {
            bytes
        };
        let excess = (self.bytes.len() + bytes.len()).saturating_sub(LIMIT);
        self.clipped |= excess > 0;
        self.bytes.drain(..excess);
        self.bytes.extend(bytes);
        self.text = None;
    }

    fn text(&mut self) -> Arc<str> {
        Arc::clone(self.text.get_or_insert_with(|| {
            String::from_utf8_lossy(self.bytes.make_contiguous()).as_ref().into()
        }))
    }
}

struct Session {
    output: Arc<Mutex<Output>>,
    cancel: Arc<AtomicBool>,
    follow: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Session {
    fn start(
        ui: &Ui,
        make_command: impl FnOnce(bool) -> Result<std::process::Command, String> + Send + 'static,
        follow: bool,
    ) -> Self {
        let output = Arc::new(Mutex::new(Output::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let ctx = ui.ctx().clone();
        let worker_output = Arc::clone(&output);
        let worker_cancel = Arc::clone(&cancel);
        let worker = std::thread::Builder::new()
            .name("docker-logs".into())
            .spawn(move || {
                let result = make_command(follow).and_then(|command| {
                    if worker_cancel.load(Ordering::Acquire) {
                        return Err("Log request canceled.".into());
                    }
                    collect(command, &worker_output, &worker_cancel, &ctx, follow)
                });
                let mut output = worker_output.lock().unwrap();
                output.done = true;
                if !worker_cancel.load(Ordering::Acquire) {
                    output.error = result.err();
                }
                ctx.request_repaint();
            });
        if let Err(error) = worker {
            let mut output = output.lock().unwrap();
            output.done = true;
            output.error = Some(format!("Could not start log reader: {error}"));
        }
        Self {
            output,
            cancel,
            follow,
        }
    }
}

fn collect(
    mut command: std::process::Command,
    output: &Arc<Mutex<Output>>,
    cancel: &AtomicBool,
    ctx: &egui::Context,
    follow: bool,
) -> Result<(), String> {
    let open = |error: io::Error| format!("Could not read Docker logs: {error}");
    let (mut reader, writer) = io::pipe().map_err(open)?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(writer.try_clone().map_err(open)?))
        .stderr(Stdio::from(writer));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(open)?;
    drop(command);
    let read_output = Arc::clone(output);
    let read_ctx = ctx.clone();
    let drain = std::thread::Builder::new()
        .name("docker-log-output".into())
        .spawn(move || -> io::Result<()> {
            let mut block = [0; 8192];
            loop {
                let len = reader.read(&mut block)?;
                if len == 0 {
                    return Ok(());
                }
                read_output.lock().unwrap().append(&block[..len]);
                read_ctx.request_repaint();
            }
        });
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire)
            || (!follow && started.elapsed() >= Duration::from_secs(15))
            || drain.is_err()
        {
            crate::docker::stop_stream(&mut child);
            break Err("Reading recent logs timed out or was interrupted.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => {
                crate::docker::stop_stream(&mut child);
                break Err(open(error));
            }
        }
    };
    if let Ok(drain) = drain {
        drain
            .join()
            .map_err(|_| "The log reader stopped unexpectedly.".to_owned())?
            .map_err(open)?;
    }
    if status?.success() {
        return Ok(());
    }
    let text = output.lock().unwrap().text();
    let lower = text.to_ascii_lowercase();
    if lower.contains("logging driver")
        && (lower.contains("does not support reading") || lower.contains("doesn't support reading"))
    {
        return Err("The logging driver does not support reading logs through Docker.".into());
    }
    Err("Docker could not read the logs. See the output for details.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_logs_stop_following_and_keep_the_captured_output() {
        let output = Arc::new(Mutex::new(Output::default()));
        output.lock().unwrap().append(b"last log line\n");
        let cancel = Arc::new(AtomicBool::new(false));
        let mut logs = Logs {
            session: Some(Session {
                output: Arc::clone(&output),
                cancel: Arc::clone(&cancel),
                follow: true,
            }),
            ..Logs::default()
        };
        let mut empty = Logs::default();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                logs.render_with(ui, true, |_| unreachable!("stale logs cannot start"));
                empty.render_with(ui, true, |_| unreachable!("stale logs cannot start"));
            });
        });
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(output.lock().unwrap().text().as_ref(), "last log line\n");
        assert!(logs.session.is_some());
        assert!(empty.session.is_none());
    }

    #[test]
    fn log_buffer_keeps_only_the_latest_bytes() {
        let mut output = Output::default();
        output.append(&vec![b'x'; LIMIT + 1]);
        output.append(b"end");
        assert_eq!(output.bytes.len(), LIMIT);
        assert!(output.text().ends_with("end"));
        assert!(output.clipped);
    }

    #[test]
    fn log_text_is_shared_until_the_stream_changes() {
        let mut output = Output::default();
        output.append(b"one\n");
        let first = output.text();
        assert!(Arc::ptr_eq(&first, &output.text()));
        output.append(b"two\n");
        assert_eq!(first.as_ref(), "one\n");
        assert_eq!(output.text().as_ref(), "one\ntwo\n");
    }
}
