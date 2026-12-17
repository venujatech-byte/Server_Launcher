impl LauncherApp {
    fn show_remote_reboot_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some((host, password)) = render_remote_reboot_modal(ctx, &mut self.remote_reboot_modal, p) {
            let host_clone = host.clone();
            let pass_clone = password.clone();
            let ctx_clone = ctx.clone();
            let rem_status = self.remote_connection_status.clone();

            launcher_core::runtime_work::spawn(move || {
                match crate::remote::reboot_remote_device(&host_clone, &pass_clone) {
                    Ok(msg) => {
                        println!("[reboot] {}", msg);
                        if let Some(status) = rem_status.lock().unwrap().get_mut(&host_clone.id) {
                            *status = Err("Rebooting device...".to_string());
                        }
                    }
                    Err(err) => {
                        eprintln!("[reboot error] {}", err);
                        if let Some(status) = rem_status.lock().unwrap().get_mut(&host_clone.id) {
                            *status = Err(format!("Reboot failed: {}", err));
                        }
                    }
                }
                ctx_clone.request_repaint();
            });

            self.import_status_msg = Some((
                format!("{} Reboot signal sent to {}", crate::lucide::REFRESH_CW, host.name),
                false,
                Instant::now(),
            ));
        }
    }
}
