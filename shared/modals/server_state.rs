#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
enum ServerFormTab {
    #[default]
    General,
    Launch,
    Advanced,
    Actions,
    Links,
}

#[derive(Default)]
pub struct AddEditModalState {
    tab: ServerFormTab,
    extra: crate::config::ExtraFields,
    editing_entry: Option<usize>,
    pub open: bool,
    pub is_edit: bool,
    pub original_key: String,

    pub selected_template_idx: usize,
    pub key: String,
    pub name: String,
    pub group: String,
    pub cwd: String,
    pub command: String,
    pub stop_command: String,
    pub port_str: String,
    pub own_console: bool,
    pub auto_restart: bool,
    pub autostart: bool,
    pub env_text: String,
    pub actions: Vec<(String, String)>,
    pub links: Vec<(String, String)>,
    pub error_msg: Option<String>,

    pub server_type: String,
    pub url: String,
    pub headers: Vec<(String, String)>,

    pub paste_json_open: bool,
    pub paste_json_input: String,
    pub paste_json_msg: Option<(String, bool)>,
}

impl AddEditModalState {
    pub fn open_new(&mut self) {
        self.tab = ServerFormTab::General;
        self.editing_entry = None;
        self.open = true;
        self.is_edit = false;
        self.original_key.clear();
        self.extra = Default::default();
        self.selected_template_idx = 0;
        self.key.clear();
        self.name.clear();
        self.group = "General".to_string();
        self.cwd = ".".to_string();
        self.command.clear();
        self.stop_command.clear();
        self.port_str = "0".to_string();
        self.own_console = false;
        self.auto_restart = false;
        self.autostart = false;
        self.env_text.clear();
        self.actions.clear();
        self.links.clear();
        self.error_msg = None;
        self.server_type = "cli".to_string();
        self.url.clear();
        self.headers.clear();
        self.paste_json_open = false;
        self.paste_json_input.clear();
        self.paste_json_msg = None;
    }

    #[allow(dead_code)]
    pub fn open_import(&mut self, name: &str, port: u16, command: &str, cwd: &str) {
        self.open_new();
        self.name = name.to_string();
        self.key = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        if self.key.is_empty() {
            self.key = format!("port_{}", port);
        }
        self.port_str = port.to_string();
        self.command = command.to_string();
        self.cwd = if cwd.is_empty() {
            ".".to_string()
        } else {
            cwd.to_string()
        };
        self.group = "Imported".to_string();
        if port > 0 {
            self.links.push((
                "Localhost".to_string(),
                format!("http://localhost:{}", port),
            ));
        }
    }

    pub fn open_edit(&mut self, cfg: &ServerConfig) {
        self.tab = ServerFormTab::General;
        self.editing_entry = None;
        self.open = true;
        self.is_edit = true;
        self.original_key = cfg.key.clone();
        self.extra.clone_from(&cfg.extra);
        self.selected_template_idx = 0;
        self.key = cfg.key.clone();
        self.name = cfg.name.clone();
        self.group = cfg.group.clone();
        self.cwd = cfg.cwd.clone();
        self.command = cfg.command.clone();
        self.stop_command = cfg.stop_command.clone();
        self.port_str = cfg.port.to_string();
        self.own_console = cfg.own_console;
        self.auto_restart = cfg.auto_restart;
        self.autostart = cfg.autostart;

        let mut env_lines = Vec::new();
        for (k, v) in &cfg.env {
            env_lines.push(format!("{}={}", k, v));
        }
        self.env_text = env_lines.join("\n");

        self.actions = cfg
            .actions
            .iter()
            .map(|a| (a.label.clone(), a.command.clone()))
            .collect();
        self.links = cfg
            .links
            .iter()
            .map(|l| (l.label.clone(), l.url.clone()))
            .collect();
        self.error_msg = None;

        self.server_type = cfg.server_type.clone().unwrap_or_else(|| "cli".to_string());
        self.url = cfg.url.clone().unwrap_or_default();
        let mut headers: Vec<(String, String)> = cfg
            .headers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        headers.sort_by(|a, b| a.0.cmp(&b.0));
        self.headers = headers;
        self.paste_json_open = false;
        self.paste_json_input.clear();
        self.paste_json_msg = None;
    }

    pub fn apply_template(&mut self, idx: usize) {
        if idx == 0 || idx > SERVER_TEMPLATES.len() {
            return;
        }
        let tpl = &SERVER_TEMPLATES[idx - 1];
        if self.name.trim().is_empty() {
            self.name = tpl.name.to_string();
        }
        if self.key.trim().is_empty() {
            self.key = tpl
                .name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string();
        }
        self.command = tpl.command.to_string();
        self.stop_command = tpl.stop_command.to_string();
        self.port_str = tpl.port.to_string();
        self.group = tpl.group.to_string();

        let env_lines: Vec<String> = tpl
            .env
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        self.env_text = env_lines.join("\n");

        self.actions = tpl
            .actions
            .iter()
            .map(|(l, c)| (l.to_string(), c.to_string()))
            .collect();
        self.links = tpl
            .links
            .iter()
            .map(|(l, u)| (l.to_string(), u.to_string()))
            .collect();
    }

    #[allow(dead_code)]
    pub fn apply_json_snippet(&mut self, input: &str) -> Result<String, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err("Nothing to parse - paste some JSON first.".to_string());
        }
        if self.cwd.trim().is_empty() {
            self.cwd = ".".to_string();
        }
        let value: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON: {}", e))?;
        let obj = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_string())?;

        let (entry_key, entry) = if let Some(servers) = obj
            .get("servers")
            .or_else(|| obj.get("mcpServers"))
            .and_then(|v| v.as_object())
        {
            servers
                .iter()
                .next()
                .map(|(k, v)| (k.clone(), v))
                .ok_or_else(|| "The servers object is empty.".to_string())?
        } else if obj.contains_key("url") || obj.contains_key("command") || obj.contains_key("type")
        {
            let key = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("custom")
                .to_string();
            (key, &value)
        } else {
            obj.iter()
                .find(|(_, v)| v.is_object())
                .map(|(k, v)| (k.clone(), v))
                .ok_or_else(|| "Could not find a server definition in the JSON.".to_string())?
        };

        let entry_obj = entry
            .as_object()
            .ok_or_else(|| "Server definition must be a JSON object.".to_string())?;

        let declared_type = entry_obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        self.server_type = if declared_type.contains("http") || entry_obj.contains_key("url") {
            "http".to_string()
        } else {
            "cli".to_string()
        };

        self.key = entry_key
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        if self.key.is_empty() {
            self.key = "custom_mcp".to_string();
        }

        self.name = entry_obj
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                entry_key
                    .split(['_', '-', '.'])
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        let mut chars = s.chars();
                        match chars.next() {
                            Some(first) => {
                                first.to_uppercase().collect::<String>() + chars.as_str()
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            });

        self.url = entry_obj
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        self.headers.clear();
        if let Some(h) = entry_obj.get("headers").and_then(|v| v.as_object()) {
            for (k, v) in h {
                let val = v
                    .as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| v.to_string());
                self.headers.push((k.clone(), val));
            }
        }

        if let Some(env) = entry_obj.get("env").and_then(|v| v.as_object()) {
            let lines: Vec<String> = env
                .iter()
                .map(|(k, v)| format!("{}={}", k, v.as_str().unwrap_or("")))
                .collect();
            if !lines.is_empty() {
                self.env_text = lines.join("\n");
            }
        }

        if self.server_type == "http" {
            self.group = "MCP".to_string();
            let mut h_args = String::new();
            for (hk, hv) in &self.headers {
                if !hk.trim().is_empty() {
                    h_args.push_str(&format!(" -H \"{}: {}\"", hk.trim(), hv.trim()));
                }
            }
            self.command = format!("curl -i{} {}", h_args, self.url.trim());
            if !self.actions.iter().any(|(l, _)| l == "Test Ping") {
                self.actions
                    .push(("Test Ping".to_string(), self.command.clone()));
            }
            if !self.url.trim().is_empty() && !self.links.iter().any(|(l, _)| l == "MCP Endpoint") {
                self.links
                    .push(("MCP Endpoint".to_string(), self.url.trim().to_string()));
            }
        } else if let Some(cmd) = entry_obj.get("command").and_then(|v| v.as_str()) {
            let mut full = cmd.to_string();
            if let Some(args) = entry_obj.get("args").and_then(|v| v.as_array()) {
                for a in args.iter().filter_map(|a| a.as_str()) {
                    full.push(' ');
                    full.push_str(a);
                }
            }
            self.command = full;
        }

        self.paste_json_msg = None;
        Ok(format!(
            "Autofilled '{}' from pasted JSON. Review the fields below and save.",
            entry_key
        ))
    }

    pub fn to_server_config(&self) -> Result<ServerConfig, String> {
        let name = self.name.trim().to_string();
        let cwd = self.cwd.trim().to_string();
        let mut command = self.command.trim().to_string();

        if name.is_empty() {
            return Err("Server name is required.".to_string());
        }
        if cwd.is_empty() {
            return Err("Working directory is required.".to_string());
        }
        if self.server_type == "http" && self.url.trim().is_empty() {
            return Err("Endpoint URL is required for HTTP / MCP servers.".to_string());
        }
        if command.is_empty() {
            if self.server_type == "http" {
                let mut h_args = String::new();
                for (hk, hv) in &self.headers {
                    if !hk.trim().is_empty() {
                        h_args.push_str(&format!(" -H \"{}: {}\"", hk.trim(), hv.trim()));
                    }
                }
                command = format!("curl -i{} {}", h_args, self.url.trim());
            } else {
                return Err("Start command is required.".to_string());
            }
        }

        let key = if self.key.trim().is_empty() {
            let derived = name
                .to_lowercase()
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>()
                .trim_matches('_')
                .to_string();
            if derived.is_empty() {
                format!("custom_{}", chrono::Local::now().timestamp())
            } else {
                derived
            }
        } else {
            self.key.trim().to_string()
        };

        let port = self.port_str.trim().parse::<u16>().unwrap_or(0);
        let group = if self.group.trim().is_empty() {
            "General".to_string()
        } else {
            self.group.trim().to_string()
        };

        // Parse environment variables
        let mut env = HashMap::new();
        for line in self.env_text.lines() {
            let line = line.trim();
            if !line.is_empty() && !line.starts_with('#') {
                if let Some((k, v)) = line.split_once('=') {
                    env.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }

        // Actions
        let actions: Vec<CustomAction> = self
            .actions
            .iter()
            .filter(|(l, c)| !l.trim().is_empty() && !c.trim().is_empty())
            .map(|(l, c)| CustomAction {
                label: l.trim().to_string(),
                command: c.trim().to_string(),
            })
            .collect();

        // Links
        let links: Vec<CustomLink> = self
            .links
            .iter()
            .filter(|(l, u)| !l.trim().is_empty() && !u.trim().is_empty())
            .map(|(l, u)| CustomLink {
                label: l.trim().to_string(),
                url: u.trim().to_string(),
            })
            .collect();

        Ok(ServerConfig {
            extra: self.extra.clone(),
            key,
            name,
            cwd,
            command,
            stop_command: self.stop_command.trim().to_string(),
            port,
            group,
            own_console: self.own_console,
            auto_restart: self.auto_restart,
            autostart: self.autostart,
            env,
            actions,
            links,
            server_type: if self.server_type == "http" {
                Some("http".to_string())
            } else {
                None
            },
            url: if self.server_type == "http" && !self.url.trim().is_empty() {
                Some(self.url.trim().to_string())
            } else {
                None
            },
            headers: self
                .headers
                .iter()
                .filter(|(k, _)| !k.trim().is_empty())
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                .collect::<HashMap<String, String>>(),
        })
    }
}
