impl Viewer {
    fn show_certificate_prompt(&mut self, ctx: &egui::Context) -> bool {
        let prompt = self.connection.as_ref().and_then(|connection| {
            let state = connection.lock().unwrap();
            state.trust_prompt.as_ref().map(|prompt| {
                (
                    prompt.subject.clone(),
                    prompt.fingerprint.clone(),
                    prompt.answer.clone(),
                    prompt.vault_review.clone(),
                )
            })
        });
        if let Some((subject, fingerprint, answer, vault_review)) = prompt {
            use super::trust::Choice;
            let previous = vault_review.as_ref().and_then(|review| review.current_fingerprint.as_deref());
            let input_is_active = vault_review.is_none() || ctx.input(|input| {
                input.focused && !input.events.iter().any(|event| {
                    matches!(event, egui::Event::WindowFocused(false))
                })
            });
            #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
            let fixture_click = if !self.fixture_trust_clicked && vault_review.is_some() && super::rdp::launch_fixture::active() {
                use super::rdp::launch_fixture as fixture;
                self.fixture_trust_clicked = true;
                let selected = std::env::var("SL_DIRECT_FIXTURE_CASE");
                let replacement = matches!(selected.as_deref(), Ok("mismatch" | "replace" | "replace-stale" | "replace-save-failed"));
                let expected_old = replacement.then(fixture::previous_fingerprint);
                if vault_review.as_ref().map(|review| review.endpoint.as_str()) != Some("certificate.invalid:3389")
                    || fingerprint != fixture::fingerprint() || previous != expected_old.as_deref()
                {
                    fixture::event("failure");
                    Some(Choice::Cancel)
                } else {
                    fixture::event("vault-review");
                    match selected.as_deref() {
                        Ok("legacy-only" | "cancel" | "mismatch") => Some(Choice::Cancel),
                        Ok("enroll" | "stale-review" | "save-failed") => Some(Choice::Always),
                        Ok("replace" | "replace-stale" | "replace-save-failed") => Some(Choice::Replace),
                        _ => { fixture::event("failure"); Some(Choice::Cancel) }
                    }
                }
            } else { None };
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Verify the RDP certificate");
                if let Some(review) = &vault_review {
                    ui.label(format!("Direct RDP endpoint: {}", review.endpoint));
                    if previous.is_some() {
                        ui.label("The certificate changed. Compare the new fingerprint with the server administrator through a separate trusted channel. If you cannot verify it, cancel.");
                    } else {
                        ui.label("Compare this verified fingerprint with the server administrator. Save it only for this endpoint in the unlocked vault.");
                    }
                } else {
                    ui.label("Compare the fingerprint with the server administrator before trusting it.");
                }
                ui.label(format!("Subject: {subject}"));
                if let Some(previous) = previous {
                    ui.label("Currently trusted SHA-256");
                    ui.monospace(previous);
                    ui.label("New certificate SHA-256");
                } else {
                    ui.label("SHA-256");
                }
                ui.monospace(fingerprint);
                ui.horizontal_wrapped(|ui| {
                    let ordinary = [
                        ("Cancel", Choice::Cancel),
                        ("Trust once", Choice::Once),
                        ("Always trust", Choice::Always),
                    ];
                    let enrollment = [("Cancel", Choice::Cancel), ("Save trust to vault", Choice::Always)];
                    let replacement = [("Cancel", Choice::Cancel), ("Replace vault trust", Choice::Replace)];
                    let options: &[_] = if previous.is_some() { &replacement }
                        else if vault_review.is_some() { &enrollment } else { &ordinary };
                    for &(label, choice) in options {
                        let clicked = ui.button(label).clicked() && input_is_active;
                        #[cfg(all(target_os = "linux", feature = "protected-startup-lab", debug_assertions))]
                        let clicked = clicked || fixture_click == Some(choice);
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
