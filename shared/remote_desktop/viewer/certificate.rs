impl Viewer {
    fn show_certificate_prompt(&self, ctx: &egui::Context) -> bool {
        let prompt = self.connection.as_ref().and_then(|connection| {
            let state = connection.lock().unwrap();
            state.trust_prompt.as_ref().map(|prompt| {
                (
                    prompt.subject.clone(),
                    prompt.fingerprint.clone(),
                    prompt.answer.clone(),
                )
            })
        });
        if let Some((subject, fingerprint, answer)) = prompt {
            use super::trust::Choice;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Verify the RDP certificate");
                ui.label(
                    "Compare the fingerprint with the server administrator before trusting it.",
                );
                ui.label(format!("Subject: {subject}"));
                ui.label("SHA-256");
                ui.monospace(fingerprint);
                ui.horizontal_wrapped(|ui| {
                    for (label, choice) in [
                        ("Cancel", Choice::Cancel),
                        ("Trust once", Choice::Once),
                        ("Always trust", Choice::Always),
                    ] {
                        if ui.button(label).clicked() {
                            let _ = answer.send(choice);
                        }
                    }
                });
            });
            return true;
        }
        false
    }
}
