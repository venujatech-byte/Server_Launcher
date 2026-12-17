impl LauncherApp {
    fn show_remote_server_start_popup(&mut self, ctx: &Context, p: &crate::theme::ThemePalette) {
        if let Some(req) = render_remote_start_server_modal(ctx, &mut self.remote_start_server_modal, p) {
            self.remote_start_server_modal.open = false;
            if let Some(host) = self.ssh_hosts.iter().find(|h| h.id == req.host_id).cloned() {
                let full_cmd = build_remote_start_cmd(&req.name, req.port.unwrap_or_default(), Some(&req.command), &req.cwd);
                if !self.run_remote_ssh_command(&host, &full_cmd, Some(ctx.clone()), true) {
                    self.remote_start_server_modal.open = true;
                } else {
                    if let Some(port) = req.port {
                        self.ssh_dockerize_projects.insert(
                            (host.id.clone(), port),
                            crate::docker::dockerize_review::SshProject::new(req.cwd.clone(), &req.command, port),
                        );
                        if let Ok(mut map) = self.remote_stopped_servers.lock() {
                            let list = map.entry(host.id.clone()).or_default();
                            if !list.iter().any(|s| s.port == port) {
                                list.push(RemoteStoppedServer {
                                    name: req.name.clone(),
                                    port,
                                    proto: "TCP".to_string(),
                                    last_pid: None,
                                    cmd: req.command.clone(),
                                    start_cmd: req.command.clone(),
                                    cwd: req.cwd.clone(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}
