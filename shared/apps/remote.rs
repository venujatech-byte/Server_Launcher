use super::install::Manager;
use std::process::{Command, Stdio};
use super::{actions::format_bytes, AppEntry, AppSource, AppsEvent, AppsManagerState};
use crate::config::SshRemoteHost;
use crate::remote::{build_ssh_command, build_ssh_pipe_command, shell_quote, ssh_probe_output, validate_password_line};
use std::time::Duration;

impl AppsManagerState {
    pub fn refresh_remote(&mut self, host: &SshRemoteHost, ctx: &egui::Context) {
        self.remote_host = Some(host.clone());
        if self.loading {
            return;
        }
        self.loading = true;
        self.status_text = "Reading SSH inventory…".into();
        let host = host.clone();
        let ctx = ctx.clone();
        let tx = self.tx.clone();
        launcher_core::runtime_work::spawn(move || {
            let result = inventory(&host);
            let (apps, status) = match result {
                Ok(apps) => (apps, "Ready".to_owned()),
                Err(error) => (Vec::new(), format!("SSH inventory failed: {error}")),
            };
            let _ = tx.send(AppsEvent::DiscoveryBatch {
                apps,
                repos: Vec::new(),
                done: true,
                status,
            });
            ctx.request_repaint();
        });
        self.apps.clear();
        self.icons.clear();
        self.confirm_uninstall = None;
        self.filtered_indices.clear();
        self.selected_index = None;
        self.dirty_filter = true;
    }
}

fn inventory(host: &SshRemoteHost) -> Result<Vec<AppEntry>, String> {
    let script = r#"
export LC_ALL=C
if command -v rpm >/dev/null 2>&1; then
    rpm -qa --qf 'rpm\t%{NAME}\t%{VERSION}-%{RELEASE}.%{ARCH}\t%{SIZE}\t%{INSTALLTIME}\n' || exit
elif command -v dpkg-query >/dev/null 2>&1; then
    dpkg-query -W -f='deb\t${binary:Package}\t${Version}\t${Installed-Size}\t${db:Status-Status}\n' || exit
elif command -v pacman >/dev/null 2>&1; then
    pacman -Q | awk '{printf "pacman\t%s\t%s\t\t\n", $1, $2}'
else
    printf '%s\n' 'No supported package database (RPM, dpkg, or pacman).' >&2
    exit 1
fi
if command -v flatpak >/dev/null 2>&1; then
    for scope in user system; do
        flatpak list "--$scope" --app --columns=application,version | awk -v scope="$scope" '{printf "flatpak\t%s\t%s\n", scope, $0}'
    done
fi
"#;
    let output = ssh_probe_output(Some(host), build_ssh_command(host, script), Duration::from_secs(20))
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(parse_entry)
        .collect())
}

fn parse_entry(line: &str) -> Option<AppEntry> {
    let mut fields = line.split('\t');
    let source = match fields.next()? {
        "rpm" => AppSource::DnfRpm,
        "deb" => AppSource::AptDpkg,
        "pacman" => AppSource::Pacman,
        "flatpak" => AppSource::Flatpak,
        _ => return None,
    };
    let flatpak_scope = if source == AppSource::Flatpak {
        match fields.next()? {
            "user" => Some(true),
            "system" => Some(false),
            _ => return None,
        }
    } else {
        None
    };
    let id = fields.next()?.trim();
    if id.is_empty()
        || !id.as_bytes()[0].is_ascii_alphanumeric()
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b".+_:-@".contains(&b))
    {
        return None;
    }
    let version = fields.next().unwrap_or("").trim();
    if source == AppSource::DnfRpm
        && (version.is_empty() || !version.bytes().all(|b| b.is_ascii_alphanumeric() || b".+_~^-".contains(&b)))
    {
        return None;
    }
    let size = fields.next().and_then(|size| size.parse::<u64>().ok());
    let metadata = fields.next();
    if source == AppSource::AptDpkg && metadata != Some("installed") {
        return None;
    }
    let size_bytes = if source == AppSource::AptDpkg {
        size.map(|size| size.saturating_mul(1024))
    } else {
        size
    };
    let installed_timestamp = if source == AppSource::DnfRpm {
        metadata.and_then(|value| value.parse::<i64>().ok())
    } else {
        None
    };
    Some(AppEntry {
        id: id.into(),
        name: id.into(),
        source,
        version: version.into(),
        size_bytes,
        size_display: size_bytes.map(format_bytes).unwrap_or_else(|| "—".into()),
        publisher_or_origin: match flatpak_scope {
            Some(true) => "Flatpak · SSH user installation".into(),
            Some(false) => "Flatpak · SSH system installation".into(),
            None => format!("{} · SSH host", source.label()),
        },
        description: String::new(),
        categories: String::new(),
        install_location: None,
        data_paths: Vec::new(),
        exec_cmd: None,
        uninstall_cmd: None,
        desktop_file: None,
        icon: None,
        installed_date: installed_timestamp
            .and_then(|value| chrono::DateTime::from_timestamp(value, 0))
            .map(|date| date.format("%Y-%m-%d").to_string()),
        installed_timestamp,
        update_available: None,
        user_installed: flatpak_scope == Some(true),
        can_launch: false,
        can_update: matches!(source, AppSource::AptDpkg | AppSource::DnfRpm | AppSource::Pacman),
        can_uninstall: true,
    })
}

pub(super) fn shell_command(command: &Command) -> String {
    std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|arg| shell_quote(&arg.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

const DETECT: &str = r#"
if command -v apt-get >/dev/null && command -v apt-cache >/dev/null; then
    printf '%s\n' apt-get
else
    for manager in dnf dnf5 dnf4 pacman; do
        if command -v "$manager" >/dev/null; then
            printf '%s\n' "$manager"
            break
        fi
    done
fi
"#;

fn probe(host: &SshRemoteHost, script: &str) -> Result<std::process::Output, String> {
    ssh_probe_output(Some(host), build_ssh_command(host, script), Duration::from_secs(45))
        .map_err(|error| format!("SSH command failed: {error}"))
}

pub(super) fn detect_manager(host: &SshRemoteHost) -> Result<Manager, String> {
    let output = probe(host, DETECT)?;
    if !output.status.success() {
        return Err(format!("Could not detect package manager: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    match String::from_utf8_lossy(&output.stdout).trim() {
        "apt-get" => Ok(Manager::Apt),
        "dnf" => Ok(Manager::Dnf("dnf")),
        "dnf5" => Ok(Manager::Dnf("dnf5")),
        "dnf4" => Ok(Manager::Dnf("dnf4")),
        "pacman" => Ok(Manager::Pacman),
        _ => Err("The remote package browser supports Linux hosts with APT, DNF, or Pacman.".into()),
    }
}

pub(super) fn privileged_command(host: &SshRemoteHost, command: &Command, has_sudo_password: bool) -> Command {
    let command = shell_command(command);
    let auth = if !has_sudo_password {
        ""
    } else {
        r#"IFS= read -r password || exit 1
if [ "$(id -u)" -ne 0 ]; then
    printf '%s\n' "$password" | sudo -S -p '' -v || exit
fi
unset password
"#
    };
    let script = format!(
        "export LC_ALL=C\n{auth}if [ \"$(id -u)\" -eq 0 ]; then {command}; else sudo -n -- {command}; fi"
    );
    if has_sudo_password {
        build_ssh_pipe_command(host, &script)
    } else {
        build_ssh_command(host, &script)
    }
}

fn stream_privileged(
    host: &SshRemoteHost, command: &Command, password: &str,
    tx: &std::sync::mpsc::Sender<AppsEvent>, ctx: &egui::Context,
) -> Result<bool, String> {
    use std::io::Write;
    validate_password_line(password)?;
    let mut cmd = privileged_command(host, command, !password.is_empty());
    cmd.stdin(if password.is_empty() { Stdio::null() } else { Stdio::piped() });
    let run = crate::launcher_logs::Run::remote(&cmd, crate::launcher_logs::Source::System, &host.id, Some(&host.name));
    run.redact_secret(password);
    crate::ssh_credentials::redact_host_secret(&run, &host);
    super::actions::stream_command_status_with_run(&mut cmd, tx, ctx, run, |child| {
        if let Some(mut input) = child.stdin.take() {
            let _ = writeln!(input, "{password}");
        }
    }).map(|status| status.success())
}

pub(super) fn validate_install(host: &SshRemoteHost, manager: Manager, package: &str) -> Result<(), String> {
    if !super::install::valid_package(package) {
        return Err("Invalid package ID.".into());
    }
    let check = match manager {
        Manager::Apt => format!("apt-cache pkgnames -- {0} | grep -Fxq -- {0}", shell_quote(package)),
        Manager::Pacman => format!("pacman -Si -- {} >/dev/null", shell_quote(package)),
        _ => return Ok(()),
    };
    if probe(host, &check)?.status.success() {
        Ok(())
    } else {
        Err(format!("Could not verify the exact package {package} on {}.", host.name))
    }
}

pub(super) fn run_package(
    host: &SshRemoteHost, manager: Manager, package: &str, remove: bool, password: &str,
    tx: &std::sync::mpsc::Sender<AppsEvent>, ctx: &egui::Context,
) -> Result<bool, String> {
    if !remove && manager == Manager::Pacman {
        validate_install(host, manager, package)?;
    }
    let (bin, args): (&str, &[&str]) = match (manager, remove) {
        (Manager::Apt, false) => ("apt-get", &["install", "--no-remove", "--no-download", "-y"]),
        (Manager::Apt, true) => ("apt-get", &["remove", "-y"]),
        (Manager::Dnf(bin), false) => (bin, &["install", "--cacheonly", "-y"]),
        (Manager::Dnf(bin), true) => (bin, &["remove", "-y"]),
        (Manager::Pacman, false) => ("pacman", &["-S", "--needed", "--noconfirm"]),
        (Manager::Pacman, true) => ("pacman", &["-R", "--noconfirm"]),
        #[cfg(windows)]
        (Manager::Winget, _) => return Err("The SSH package workflow is for Linux hosts.".into()),
    };
    let mut cmd = Command::new(bin);
    cmd.args(args).args(["--", package]);
    stream_privileged(host, &cmd, password, tx, ctx)
}

pub(super) fn check_updates(host: SshRemoteHost, tx: std::sync::mpsc::Sender<AppsEvent>, ctx: egui::Context) {
    launcher_core::runtime_work::spawn(move || {
        let mut updates = std::collections::HashMap::new();
        let result = (|| {
            let manager = detect_manager(&host)?;
            let script = match manager {
                Manager::Apt => "LC_ALL=C apt list --upgradable".to_owned(),
                Manager::Dnf(bin) => format!("LC_ALL=C {bin} -q check-update"),
                Manager::Pacman => "LC_ALL=C pacman -Qu".to_owned(),
                #[cfg(windows)]
                Manager::Winget => unreachable!(),
            };
            let output = probe(&host, &script)?;
            if !(output.status.success()
                || matches!(manager, Manager::Dnf(_)) && output.status.code() == Some(100)
                || manager == Manager::Pacman && output.status.code() == Some(1) && output.stderr.is_empty())
            {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
            }
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if matches!(manager, Manager::Dnf(_)) && line.starts_with("Obsoleting") {
                    break;
                }
                let mut fields = line.split_whitespace();
                let row = match manager {
                    Manager::Apt => line.split_once('/').and_then(|(name, detail)| detail.split_whitespace().nth(1).map(|version| (name, version))),
                    Manager::Dnf(_) => fields.next().and_then(|name| name.rsplit_once('.')).and_then(|(name, _)| fields.next().map(|version| (name, version))),
                    Manager::Pacman => fields.next().zip(fields.nth(2)),
                    #[cfg(windows)]
                    Manager::Winget => unreachable!(),
                };
                if let Some((name, version)) = row {
                    if super::install::valid_package(name) {
                        updates.insert(name.to_owned(), version.to_owned());
                    }
                }
            }
            Ok(())
        })();
        let status = match result {
            Ok(()) => format!("{} update(s) found on {}.", updates.len(), host.name),
            Err(error) => format!("Could not check updates on {}. {}", host.name, error),
        };
        let _ = tx.send(AppsEvent::UpdatesChecked { updates, status });
        ctx.request_repaint();
    });
}

pub(super) fn update(state: &mut AppsManagerState, host: &SshRemoteHost, apps: Vec<AppEntry>, ctx: &egui::Context) {
    if state.task_running || state.loading || state.checking_updates {
        return;
    }
    state.task_running = true;
    let host = host.clone();
    let password = state.package_installer.sudo_password.clone();
    let tx = state.tx.clone();
    let ctx = ctx.clone();
    launcher_core::runtime_work::spawn(move || {
        let _ = tx.send(AppsEvent::TaskStarted { title: format!("Updating packages on {}", host.name) });
        ctx.request_repaint();
        let result = detect_manager(&host).and_then(|manager| {
            let (source, bin, args): (AppSource, &str, &[&str]) = match manager {
                Manager::Apt => (AppSource::AptDpkg, "apt-get", &["install", "-y", "--only-upgrade", "--no-remove"]),
                Manager::Dnf(bin) => (AppSource::DnfRpm, bin, &["upgrade", "-y"]),
                Manager::Pacman => (AppSource::Pacman, "pacman", &["-S", "--noconfirm"]),
                #[cfg(windows)]
                Manager::Winget => unreachable!(),
            };
            if apps.is_empty() || apps.iter().any(|app| app.source != source) {
                return Err("The selected packages do not match the remote package manager.".into());
            }
            let mut cmd = Command::new(bin);
            cmd.args(args).arg("--").args(apps.iter().map(|app| &app.id));
            stream_privileged(&host, &cmd, &password, &tx, &ctx)
        });
        let success = matches!(result, Ok(true));
        let summary = match result {
            Ok(true) => format!("Updates completed on {}.", host.name),
            Ok(false) => format!("Remote update failed on {}. See the task log.", host.name),
            Err(error) => error,
        };
        let _ = tx.send(AppsEvent::TaskFinished { success, summary, refresh_needed: success });
        ctx.request_repaint();
    });
}

pub(super) fn uninstall(state: &mut AppsManagerState, host: &SshRemoteHost, app: AppEntry, ctx: &egui::Context) {
    if state.task_running || state.loading || state.checking_updates {
        return;
    }
    state.task_running = true;
    let host = host.clone();
    let password = state.package_installer.sudo_password.clone();
    let ctx = ctx.clone();
    let tx = state.tx.clone();
    launcher_core::runtime_work::spawn(move || {
        let _ = tx.send(AppsEvent::TaskStarted { title: format!("Uninstalling {} on {}", app.name, host.name) });
        ctx.request_repaint();
        let result = match app.source {
            AppSource::Flatpak if app.user_installed => {
                let script = format!("flatpak uninstall --user -y -- {}", shell_quote(&app.id));
                let mut cmd = build_ssh_command(&host, &script);
                super::actions::stream_command_output(cmd.stdin(Stdio::null()), &tx, &ctx)
            }
            AppSource::Flatpak => {
                let mut cmd = Command::new("flatpak");
                cmd.args(["uninstall", "--system", "-y", "--", &app.id]);
                stream_privileged(&host, &cmd, &password, &tx, &ctx)
            }
            AppSource::AptDpkg => run_package(&host, Manager::Apt, &app.id, true, &password, &tx, &ctx),
            AppSource::Pacman => run_package(&host, Manager::Pacman, &app.id, true, &password, &tx, &ctx),
            AppSource::DnfRpm => match detect_manager(&host) {
                Ok(manager @ Manager::Dnf(_)) => {
                    let package = format!("{}-{}", app.id, app.version);
                    run_package(&host, manager, &package, true, &password, &tx, &ctx)
                }
                _ => Err("No supported DNF executable found on the remote host.".into()),
            },
            _ => Err("Uninstall is unavailable for this package source.".into()),
        };
        let success = matches!(result, Ok(true));
        let summary = match result {
            Ok(true) => format!("Uninstalled {} on {}.", app.name, host.name),
            Ok(false) => format!("Could not uninstall {} on {}. See the task log.", app.name, host.name),
            Err(error) => error,
        };
        let _ = tx.send(AppsEvent::TaskFinished { success, summary, refresh_needed: success });
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_command_quotes_each_remote_argument() {
        let mut cmd = Command::new("apt-cache");
        cmd.args(["search", "--", "one'; echo two"]);
        assert_eq!(shell_command(&cmd), "'apt-cache' 'search' '--' 'one'\\''; echo two'");
    }

    #[test]
    fn package_sudo_password_uses_verified_non_pty_transport() {
        let host: SshRemoteHost = serde_json::from_str(
            r#"{"id":"test","name":"Fixture","host":"example.invalid","port":2222}"#,
        ).unwrap();
        let package = Command::new("package-fixture");
        let baseline = privileged_command(&host, &package, false);
        let protected = privileged_command(&host, &package, true);
        let argv = |cmd: &Command| cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let normal = argv(&baseline);
        let secure = argv(&protected);
        assert!(!normal.iter().any(|arg| arg == "-T"));
        for expected in ["-T", "StrictHostKeyChecking=yes", "ubuntu@example.invalid", "2222"] {
            assert!(secure.iter().any(|arg| arg == expected));
        }
        assert!(!normal.last().unwrap().contains("IFS= read"));
        assert!(secure.last().unwrap().contains("IFS= read"));
    }

    #[test]
    fn parses_installed_debs_and_converts_kibibytes() {
        let entry = parse_entry("deb\thtop\t3.4\t42\tinstalled").unwrap();
        assert_eq!(entry.size_bytes, Some(42 * 1024));
        assert!(parse_entry("deb\thtop\t3.4\t42\tconfig-files").is_none());
        assert!(entry.can_uninstall);
        assert!(parse_entry("flatpak\tuser\torg.example.App\t1").unwrap().user_installed);
    }
}
