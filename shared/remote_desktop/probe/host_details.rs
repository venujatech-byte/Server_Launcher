fn host_detail_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    palette: &crate::theme::ThemePalette,
    tooltip: Option<&str>,
) {
    ui.horizontal_top(|ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(96.0, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(96.0);
                ui.label(egui::RichText::new(label).small().color(palette.text_muted));
            },
        );
        ui.add_space(8.0);
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(egui::RichText::new(value).color(palette.text_primary))
                            .wrap(),
                    );
                },
            )
            .response;
        if let Some(text) = tooltip {
            response.on_hover_text(text);
        }
    });
}

fn footer_actions(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
    checking: bool,
) -> Vec<(&'static str, Intent, bool)> {
    use super::setup::model::ServiceState::*;
    let Some(report) = report else {
        return vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    };
    let service = report.service(protocol);
    let state = service.state();
    let mut actions = match state {
        RunningSystemd | RunningManual => {
            vec![
                ("Restart", Intent::Restart, true),
                ("Stop", Intent::Stop, true),
            ]
        }
        InstalledStopped if protocol == DesktopProtocol::Rdp => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        InstalledStopped => vec![("Start", Intent::Start, true)],
        Failed => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        NotInstalled => vec![("Install", Intent::InstallAndStart, true)],
        Unknown => vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ],
    };
    if checking && state != NotInstalled {
        actions = vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    }
    actions
}
