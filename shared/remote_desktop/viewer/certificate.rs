impl Viewer {
    fn show_certificate_prompt(&mut self, ctx: &egui::Context) -> bool {
        let prompt = self.connection.as_ref().and_then(|connection| {
            let state = connection.lock().unwrap();
            state.trust_prompt.as_ref().map(|prompt| {
                (
                    prompt.subject.clone(),
                    prompt.fingerprint.clone(),
                    prompt.answer.clone(),
                    prompt.vault_endpoint.clone(),
                )
            })
        });
        if let Some((subject, fingerprint, answer, vault_endpoint)) = prompt {
            use super::trust::Choice;
            #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
            let fixture_click = if !self.fixture_trust_clicked && vault_endpoint.is_some() && super::rdp::launch_fixture::active() {
                use super::rdp::launch_fixture as fixture;
                self.fixture_trust_clicked = true;
                if vault_endpoint.as_deref() != Some("certificate.invalid:3389") || fingerprint != fixture::fingerprint() {
                    fixture::event("failure");
                    Some(Choice::Cancel)
                } else {
                    fixture::event("vault-review");
                    match std::env::var("SL_DIRECT_FIXTURE_CASE").as_deref() {
                        Ok("legacy-only" | "cancel") => Some(Choice::Cancel),
                        Ok("enroll" | "stale-review" | "save-failed") => Some(Choice::Always),
                        _ => { fixture::event("failure"); Some(Choice::Cancel) }
                    }
                }
            } else { None };
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Verify the RDP certificate");
                if let Some(endpoint) = &vault_endpoint {
                    ui.label(format!("Direct RDP endpoint: {endpoint}"));
                    ui.label("Compare this verified fingerprint with the server administrator. Save it only for this endpoint in the unlocked vault.");
                } else {
                    ui.label("Compare the fingerprint with the server administrator before trusting it.");
                }
                ui.label(format!("Subject: {subject}"));
                ui.label("SHA-256");
                ui.monospace(fingerprint);
                ui.horizontal_wrapped(|ui| {
                    let ordinary = [
                        ("Cancel", Choice::Cancel),
                        ("Trust once", Choice::Once),
                        ("Always trust", Choice::Always),
                    ];
                    let vault = [("Cancel", Choice::Cancel), ("Save trust to vault", Choice::Always)];
                    let options: &[_] = if vault_endpoint.is_some() { &vault } else { &ordinary };
                    for &(label, choice) in options {
                        let clicked = ui.button(label).clicked();
                        #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
                        let clicked = clicked || matches!((choice, fixture_click), (Choice::Cancel, Some(Choice::Cancel)) | (Choice::Always, Some(Choice::Always)));
                        if clicked {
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
