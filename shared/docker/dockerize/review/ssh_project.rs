//! Connect the SSH Servers panel and its Console to Dockerize.

use super::*;

pub struct SshProject {
    launch: dockerize::Launch,
    pub(super) directory: String,
    pub(super) logs: Arc<Mutex<VecDeque<crate::service::LogEntry>>>,
}

impl SshProject {
    pub fn new(directory: String, command: &str, port: u16) -> Self {
        Self {
            directory,
            launch: dockerize::Launch::new(command, port),
            logs: Default::default(),
        }
    }

    pub fn tools(
        &self,
        ui: &mut Ui,
        machine: &str,
        port: u16,
        review: &mut Option<ProjectReview>,
        palette: &crate::theme::ThemePalette,
    ) -> Option<String> {
        let mut folder = None;
        ui.horizontal_wrapped(|ui| {
            let button = |icon, label| {
                egui::Button::new(
                    RichText::new(format!("{icon} {label}"))
                        .size(11.0)
                        .color(palette.text_secondary),
                )
                .fill(palette.bg_button)
                .stroke(egui::Stroke::NONE)
                .rounding(8.0)
            };
            if ui.add(button(crate::lucide::FOLDER, "Folder")).clicked() {
                folder = Some(if self.directory.is_empty() {
                    ".".into()
                } else {
                    self.directory.clone()
                });
            }
            if crate::docker::ui_kit::action_clicked(
                ui, review.is_none(),
                button(crate::lucide::PACKAGE, "Dockerize"),
                "Close the current Dockerize review first.",
            ) {
                let mut project = ProjectReview::new(
                    machine.into(),
                    self.directory.clone(),
                    Arc::downgrade(&self.logs),
                );
                project.launch = self.launch;
                *review = Some(project);
            }
        });
        if let Ok(logs) = self.logs.lock() {
            if !logs.is_empty() {
                egui::CollapsingHeader::new("Dockerize Console")
                    .id_salt((machine, port))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("dockerize-console", machine, port))
                            .max_height(120.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                let text = logs
                                    .iter()
                                    .skip(logs.len().saturating_sub(200))
                                    .map(|line| line.text.as_ref())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                ui.add(
                                    egui::Label::new(RichText::new(text).monospace())
                                        .selectable(true),
                                );
                            });
                    });
            }
        }
        folder
    }
}
