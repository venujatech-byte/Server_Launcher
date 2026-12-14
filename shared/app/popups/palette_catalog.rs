impl LauncherApp {
    fn collect_palette_actions(&self) -> Vec<(String, PaletteAction)> {
        let mut items = Vec::new();

        // 1. Server Start / Stop / Restart & View Logs
        for s in &self.services {
            let grp_tag = if s.config.group.is_empty() {
                String::new()
            } else {
                format!(" [{}]", s.config.group)
            };

            if s.state == ServiceState::Running || s.state == ServiceState::Starting {
                items.push((
                    format!("{}  Stop {}{}", crate::lucide::STOP, s.config.name, grp_tag),
                    PaletteAction::StopServer(s.config.key.clone()),
                ));
                items.push((
                    format!("{}  Restart {}{}", crate::lucide::REFRESH_CW, s.config.name, grp_tag),
                    PaletteAction::RestartServer(s.config.key.clone()),
                ));
            } else {
                items.push((
                    format!("{}  Start {}{}", crate::lucide::PLAY, s.config.name, grp_tag),
                    PaletteAction::StartServer(s.config.key.clone()),
                ));
            }
            items.push((
                format!("{}  View logs: {}", crate::lucide::SCRIPT, s.config.name),
                PaletteAction::SelectTab(s.config.key.clone()),
            ));

            // Custom actions
            for act in &s.config.actions {
                items.push((
                    format!("{}  {} [{}]", crate::lucide::ZAP, act.label, s.config.name),
                    PaletteAction::RunAction {
                        key: s.config.key.clone(),
                        command: act.command.clone(),
                    },
                ));
            }

            // Links
            for lnk in &s.config.links {
                items.push((
                    format!("{}  Open {} ({})", crate::lucide::LINK, lnk.label, lnk.url),
                    PaletteAction::OpenLink(lnk.url.clone()),
                ));
            }
        }

        // 2. Group actions
        let mut groups = BTreeSet::new();
        for s in &self.services {
            groups.insert(s.config.group.clone());
        }
        for g in groups {
            items.push((
                format!("{}  Start Group: {}", crate::lucide::PLAY, g),
                PaletteAction::StartGroup(g.clone()),
            ));
            items.push((
                format!("{}  Stop Group: {}", crate::lucide::STOP, g),
                PaletteAction::StopGroup(g.clone()),
            ));
        }

        // 3. Global actions
        items.push((
            format!("{}  Start All Servers", crate::lucide::PLAY),
            PaletteAction::StartAll,
        ));
        items.push((
            format!("{}  Stop All Servers", crate::lucide::STOP),
            PaletteAction::StopAll,
        ));

        // 4. Color Themes
        for thm in ThemeMode::all() {
            items.push((
                format!("{}  Switch Theme: {} {}", crate::lucide::PALETTE, thm.emoji(), thm.name()),
                PaletteAction::SetTheme(thm.id_str().to_string()),
            ));
        }

        // 5. Autostart Actions
        let app_auto = crate::autostart::is_app_autostart_enabled();
        items.push((
            format!("{}  App Autostart on System Login: {}", crate::lucide::ROCKET, if app_auto { "Disable" } else { "Enable" }),
            PaletteAction::ToggleAppAutostart,
        ));

        for s in &self.services {
            items.push((
                format!(
                    "{}  Server Autostart on Launch: {} ({})",
                    crate::lucide::ROCKET,
                    s.config.name,
                    if s.config.autostart { "Disable" } else { "Enable" }
                ),
                PaletteAction::ToggleServerAutostart(s.config.key.clone()),
            ));
        }

        for host in &self.ssh_hosts {
            for protocol in crate::remote_desktop::credentials::DesktopProtocol::ALL {
                items.push((
                    format!("Connect {}: {}", protocol.label(), host.name),
                    PaletteAction::OpenRemoteDesktop(host.id.clone(), protocol),
                ));
            }
        }
        items
    }

    fn handle_global_shortcuts(&mut self, ctx: &Context) {
        // Ctrl+P / Ctrl+K: Quick Launch & Command Palette
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::P))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::P))
            || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::K))
        {
            self.palette_modal.open = !self.palette_modal.open;
            self.palette_modal.query.clear();
            self.palette_modal.selected_idx = 0;
        }

        // Ctrl+F: Search in Overview or Find in server logs
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F))
        {
            if self.active_tab == "overview" {
                self.focus_overview_search = true;
            } else {
                let current = self.search_open.get(&self.active_tab).copied().unwrap_or(false);
                self.search_open.insert(self.active_tab.clone(), !current);
            }
        }

        // Ctrl+A: Start all
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::A))
        {
            self.start_all();
        }

        // Ctrl+X: Stop all
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::X))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::X))
        {
            self.stop_all();
        }

        // Ctrl+,: Settings
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma))
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Comma))
        {
            self.settings_modal_open = !self.settings_modal_open;
        }
    }
}
