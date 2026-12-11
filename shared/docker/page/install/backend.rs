//! Detect the target platform and execute only the commands shown in the approved plan.

use crate::{
    config::SshRemoteHost,
    docker::{discovery::output_text, quote_posix, ssh_engine::build_docker_binary_ssh_command},
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{
    process::{Command, Output},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zeroize::Zeroizing;

#[path = "engine.rs"]
mod engine;

const LINUX_SCAN: &str = r#"
[ "$(uname -s)" = Linux ] || exit 1
ID= VERSION_ID= PRETTY_NAME=
if [ -r /etc/os-release ]; then . /etc/os-release; fi
printf 'platform=linux\nid=%s\nversion=%s\nname=%s\narch=%s\n' "$ID" "$VERSION_ID" "$PRETTY_NAME" "$(uname -m)"
if [ "$(id -u)" = 0 ]; then privilege=root
elif command -v sudo >/dev/null 2>&1; then privilege=sudo
elif command -v doas >/dev/null 2>&1; then privilege=doas
else privilege=none; fi
printf 'privilege=%s\n' "$privilege"
for manager in apt-get dnf apk; do
    if command -v "$manager" >/dev/null 2>&1; then printf 'manager=%s\n' "$manager"; break; fi
done
if command -v docker >/dev/null 2>&1; then printf 'docker=yes\n'; else printf 'docker=no\n'; fi
if command -v dockerd >/dev/null 2>&1; then printf 'engine_binary=yes\n'; fi
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    printf 'init=systemd\n'
    if [ "$(systemctl show docker.service -p LoadState --value 2>/dev/null)" = loaded ]; then printf 'engine_installed=yes\n'; fi
    if systemctl is-active --quiet docker.service 2>/dev/null; then printf 'engine_running=yes\n'; fi
elif [ -d /run/openrc ] && command -v rc-service >/dev/null 2>&1; then
    printf 'init=openrc\n'
    if [ -x /etc/init.d/docker ]; then printf 'engine_installed=yes\n'; fi
    if rc-service docker status >/dev/null 2>&1; then printf 'engine_running=yes\n'; fi
fi
if command -v curl >/dev/null 2>&1 && command -v tar >/dev/null 2>&1 &&
    command -v sha256sum >/dev/null 2>&1 && command -v install >/dev/null 2>&1 &&
    command -v awk >/dev/null 2>&1 && command -v find >/dev/null 2>&1; then
    printf 'archive_tools=yes\n'
fi
"#;

const WINDOWS_SCAN: &str = r#"
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne 'Win32NT') { exit 1 }
$os = Get-CimInstance Win32_OperatingSystem
$arch = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITEW6432')
if (!$arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
'platform=windows'
"id=windows"
"version=$($os.Version)"
"name=$($os.Caption)"
"arch=$arch"
"product_type=$($os.ProductType)"
"build=$($os.BuildNumber)"
$desktop = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\DockerDesktop\Docker Desktop.exe'),
    (Join-Path $env:ProgramFiles 'Docker\Docker\Docker Desktop.exe')
) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if ($desktop) { 'engine_installed=yes' }
$cli = Get-Command docker.exe -ErrorAction SilentlyContinue
$link = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\docker.exe'
$desktopCli = $desktop -and (Test-Path -LiteralPath (Join-Path (Split-Path -Parent $desktop) 'resources\bin\docker.exe'))
if ($cli -or $desktopCli -or (Test-Path -LiteralPath $link)) { 'docker=yes' } else { 'docker=no' }
if (Get-Command winget.exe -ErrorAction SilentlyContinue) { 'manager=winget' }
"#;

const APT_REPO: &str = r#"
. /etc/os-release
distro=$ID
case "$ID" in
    ubuntu) suite=${UBUNTU_CODENAME:-${VERSION_CODENAME:-}} ;;
    debian) suite=${VERSION_CODENAME:-} ;;
    raspbian)
        case "$(uname -m)" in armv7l|aarch64) ;; *) exit 1 ;; esac
        distro=debian
        suite=${VERSION_CODENAME:-}
        ;;
    *) exit 1 ;;
esac
case "$suite" in ''|*[!a-z0-9-]*) printf '%s\n' 'Unsupported APT release codename.' >&2; exit 1 ;; esac
if apt-cache show docker-ce-cli docker-ce 2>/dev/null | grep -q '^Package: docker-ce$'; then exit 0; fi
repo="https://download.docker.com/linux/$distro"
key=/etc/apt/keyrings/docker.asc
source=/etc/apt/sources.list.d/docker.sources
legacy=/etc/apt/sources.list.d/docker.list
if [ -e "$source" ] || [ -L "$source" ] || [ -e "$legacy" ] || [ -L "$legacy" ]; then
    printf '%s\n' 'An existing Docker APT source did not provide docker-ce-cli. Review that source first.' >&2
    exit 1
fi
DEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove ca-certificates curl
install -d -m 0755 /etc/apt/keyrings
if [ ! -e "$key" ] && [ ! -L "$key" ]; then
    tmp=$(mktemp /etc/apt/keyrings/docker.asc.XXXXXX)
    trap 'rm -f -- "$tmp"' EXIT
    curl --proto '=https' --proto-redir '=https' -fsSL "$repo/gpg" -o "$tmp"
    chmod 0644 "$tmp"
    ln -- "$tmp" "$key"
    rm -f -- "$tmp"
    trap - EXIT
fi
arch=$(dpkg --print-architecture)
tmp=$(mktemp /etc/apt/sources.list.d/docker.sources.XXXXXX)
trap 'rm -f -- "$tmp"' EXIT
printf 'Types: deb\nURIs: %s\nSuites: %s\nComponents: stable\nArchitectures: %s\nSigned-By: %s\n' "$repo" "$suite" "$arch" "$key" > "$tmp"
chmod 0644 "$tmp"
ln -- "$tmp" "$source"
"#;

const STATIC_CLI: &str = r#"
case "$(uname -m)" in x86_64|aarch64) arch=$(uname -m) ;; *) exit 1 ;; esac
archive=docker-cli_29.10.2.tgz
base="https://download.docker.com/linux/static/stable/$arch"
tmp=$(mktemp -d)
dest=
trap 'rm -rf -- "$tmp"; if [ -n "$dest" ]; then rm -f -- "$dest"; fi' EXIT
cd "$tmp"
printf '%s\n' 'Downloading the Docker CLI archive and checksum…'
curl --proto '=https' --proto-redir '=https' -fsSL "$base/$archive" -o "$archive"
curl --proto '=https' --proto-redir '=https' -fsSL "$base/$archive.sha256" -o checksum
expected=$(awk 'NR == 1 {print $1}' checksum)
[ "${#expected}" = 64 ]
case "$expected" in *[!0-9a-fA-F]*) exit 1 ;; esac
printf '%s  %s\n' "$expected" "$archive" | sha256sum -c -
mkdir unpacked
tar -xzf "$archive" -C unpacked
cli=$(find unpacked -type f -name docker -print -quit)
[ -n "$cli" ]
install -d -m 0755 /usr/local/bin
dest=$(mktemp /usr/local/bin/docker.XXXXXX)
install -m 0755 "$cli" "$dest"
ln -- "$dest" /usr/local/bin/docker
"#;

const WINGET_INSTALL: &str = r#"
$ErrorActionPreference = 'Stop'
winget.exe install --id Docker.DockerCLI --exact --source winget --scope user --silent --disable-interactivity --accept-package-agreements --accept-source-agreements
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
"#;
const WINDOWS_VERIFY: &str = r#"
$ErrorActionPreference = 'Stop'
$cli = Get-Command docker.exe -ErrorAction SilentlyContinue
if ($cli) { & $cli.Source --version; exit $LASTEXITCODE }
$link = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\docker.exe'
& $link --version
exit $LASTEXITCODE
"#;

#[derive(Clone)]
pub(super) struct Target(pub(super) Option<SshRemoteHost>);

impl Target {
    pub(super) fn new(host: Option<&SshRemoteHost>) -> Self {
        Self(host.cloned().map(|mut host| {
            host.remote_cwd.clear();
            host.strict_host_key = true;
            host
        }))
    }

    fn command(
        &self,
        windows: bool,
        script: &str,
        privilege: Privilege,
        password: bool,
    ) -> Command {
        let args = if windows {
            let encoded = STANDARD.encode(
                script
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>(),
            );
            vec![
                "powershell.exe".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-EncodedCommand".into(),
                encoded,
            ]
        } else {
            unix_args(script, privilege, password)
        };
        if let Some(host) = &self.0 {
            let command = if windows {
                args.join(" ")
            } else {
                args.iter()
                    .map(|arg| quote_posix(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            build_docker_binary_ssh_command(host, &command)
        } else {
            let mut command = Command::new(&args[0]);
            command.args(&args[1..]);
            #[cfg(windows)]
            crate::commands::hide_console(&mut command);
            command
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Privilege {
    #[default]
    Direct,
    Sudo,
    Doas,
}

fn unix_args(script: &str, privilege: Privilege, password: bool) -> Vec<String> {
    let mut args = match (privilege, password) {
        (Privilege::Sudo, true) => vec!["sudo", "-S", "-p", "", "--"],
        (Privilege::Sudo, false) => vec!["sudo", "-n", "--"],
        (Privilege::Doas, _) => vec!["doas", "-n", "--"],
        (Privilege::Direct, _) => vec![],
    };
    args.extend(["sh", "-ec", script]);
    args.into_iter().map(str::to_owned).collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Facts {
    pub(super) windows: bool,
    pub(super) id: String,
    pub(super) version: String,
    pub(super) name: String,
    pub(super) arch: String,
    pub(super) manager: String,
    pub(super) installed: bool,
    init: String,
    product_type: Option<u32>,
    windows_build: Option<u32>,
    engine_installed: bool,
    engine_binary: bool,
    engine_running: bool,
    privilege: Option<Privilege>,
    archive_tools: bool,
}

impl Facts {
    fn parse(output: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(output);
        let get = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(name, _)| *name == key)
                .map_or("", |(_, value)| value.trim())
        };
        let windows = match get("platform") {
            "linux" => false,
            "windows" => true,
            _ => return None,
        };
        let installed = match get("docker") {
            "yes" => true,
            "no" => false,
            _ => return None,
        };
        let privilege = match get("privilege") {
            "root" => Some(Privilege::Direct),
            "sudo" => Some(Privilege::Sudo),
            "doas" => Some(Privilege::Doas),
            _ => None,
        };
        let display = |key| {
            get(key)
                .chars()
                .filter(|ch| !ch.is_control())
                .take(140)
                .collect::<String>()
        };
        Some(Self {
            windows,
            installed,
            privilege,
            id: display("id"),
            version: display("version"),
            name: display("name"),
            arch: display("arch"),
            manager: display("manager"),
            init: display("init"),
            product_type: get("product_type").parse().ok(),
            windows_build: get("build").parse().ok(),
            engine_installed: get("engine_installed") == "yes",
            engine_binary: get("engine_binary") == "yes",
            engine_running: get("engine_running") == "yes",
            archive_tools: get("archive_tools") == "yes",
        })
    }
}

fn read(
    target: &Target,
    windows: bool,
    script: &str,
    cancel: &AtomicBool,
) -> Result<Output, String> {
    crate::docker::transport::capture::output(
        target.command(windows, script, Privilege::Direct, false),
        Duration::from_secs(15),
        Some(cancel),
        None,
    )
    .map_err(|error| error.to_string())
}

pub(super) fn scan(target: &Target, cancel: &AtomicBool) -> Result<Facts, String> {
    let linux =
        (!cfg!(windows) || target.0.is_some()).then(|| read(target, false, LINUX_SCAN, cancel));
    if let Some(Ok(output)) = &linux {
        if output.status.success() {
            if let Some(facts) = Facts::parse(&output.stdout) {
                return Ok(facts);
            }
        } else if output.status.code() == Some(255) {
            return Err(output_text(output));
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Err("OS scan canceled.".into());
    }
    if cfg!(windows) || target.0.is_some() {
        if let Ok(output) = read(target, true, WINDOWS_SCAN, cancel) {
            if output.status.success() {
                if let Some(facts) = Facts::parse(&output.stdout) {
                    return Ok(facts);
                }
            }
        }
    }
    Err(match linux {
        Some(Err(error)) => format!("Could not scan the target OS: {error}"),
        _ => "Could not identify a Linux or Windows target. Check the host connection and shell."
            .into(),
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Step {
    title: &'static str,
    script: &'static str,
    elevated: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Mode {
    #[default]
    Engine,
    Cli,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Plan {
    pub(super) mode: Mode,
    remote: bool,
    pub(super) method: &'static str,
    pub(super) action: &'static str,
    pub(super) note: &'static str,
    windows: bool,
    privilege: Privilege,
    steps: Vec<Step>,
}

impl Plan {
    pub(super) fn build(facts: &Facts, mode: Mode, remote: bool) -> Result<Self, &'static str> {
        if mode == Mode::Engine {
            return engine::plan(facts, remote);
        }
        if facts.installed {
            return Err("The target can already find Docker. Refresh the connection.");
        }
        let mut plan = Self {
            mode, remote, method: "", action: "Install Docker CLI", note: "Installs the Docker CLI. Container management also needs a reachable Docker Engine.",
            windows: facts.windows, privilege: Privilege::Direct, steps: Vec::new(),
        };
        if facts.windows {
            if !facts.arch.eq_ignore_ascii_case("amd64") && !facts.arch.eq_ignore_ascii_case("x64")
            {
                return Err("This Windows architecture requires manual installation.");
            }
            if facts.manager != "winget" {
                return Err("WinGet is unavailable on this Windows target. Use Docker’s manual installation instructions.");
            }
            plan.method = "WinGet · Docker.DockerCLI";
            plan.steps.push(Step {
                title: "Install Docker CLI with WinGet",
                script: WINGET_INSTALL,
                elevated: false,
            });
            plan.steps.push(Step {
                title: "Verify Docker CLI",
                script: WINDOWS_VERIFY,
                elevated: false,
            });
            return Ok(plan);
        }
        plan.privilege = facts.privilege.ok_or(
            "Installation requires root, sudo, or noninteractive doas on this Linux target.",
        )?;
        let package = |title, script| Step {
            title,
            script,
            elevated: true,
        };
        match (facts.id.as_str(), facts.manager.as_str()) {
            ("ubuntu" | "debian", "apt-get") => {
                plan.method = "APT · docker-ce-cli";
                plan.steps.extend([
                    package("Refresh APT indexes", "apt-get update"),
                    package("Configure Docker’s signed APT source if needed", APT_REPO),
                    package("Install Docker CLI", "apt-get update\nDEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove docker-ce-cli"),
                ]);
            }
            ("fedora", "dnf") => {
                plan.method = "Fedora · docker-cli";
                plan.steps.push(package("Install Docker CLI", "dnf -y install docker-cli"));
            }
            ("alpine", "apk") => {
                plan.method = "Alpine · docker-cli";
                plan.steps.extend([
                    package("Refresh APK indexes", "apk update"),
                    package("Install Docker CLI", "apk add docker-cli"),
                ]);
            }
            _ if matches!(facts.arch.as_str(), "x86_64" | "aarch64") && facts.archive_tools => {
                plan.method = "Docker standalone CLI · 29.10.2";
                plan.note = "Installs a checksum-verified CLI in /usr/local/bin. This binary needs manual updates and requires a reachable Docker Engine.";
                plan.steps.push(package("Download, verify, and install Docker CLI", STATIC_CLI));
            }
            _ => return Err("This Linux target needs manual installation. The standalone installer requires x86-64 or ARM64 and the archive tools."),
        }
        plan.steps.push(Step {
            title: "Verify Docker CLI",
            script: "docker --version",
            elevated: false,
        });
        Ok(plan)
    }

    pub(super) fn accepts_password(&self) -> bool {
        self.privilege == Privilege::Sudo
    }

    pub(super) fn count(&self) -> usize {
        self.steps.len()
    }

    pub(super) fn commands(
        &self,
        password: bool,
    ) -> impl Iterator<Item = (&'static str, String)> + '_ {
        self.steps.iter().map(move |step| {
            let command = if self.windows {
                step.script.trim().to_owned()
            } else {
                let privilege = if step.elevated {
                    self.privilege
                } else {
                    Privilege::Direct
                };
                unix_args(step.script.trim(), privilege, password)
                    .iter()
                    .map(|arg| quote_posix(arg))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            (step.title, command)
        })
    }
}

pub(super) enum Progress {
    Step(usize, &'static str),
    Output(String),
}

pub(super) fn install(
    target: &Target,
    reviewed: &Facts,
    plan: &Plan,
    password: Zeroizing<String>,
    cancel: &AtomicBool,
    mut emit: impl FnMut(Progress),
) -> Result<(), String> {
    if password.contains(['\0', '\r', '\n']) {
        return Err("Enter a single-line sudo password.".into());
    }
    let current = scan(target, cancel)?;
    if &current != reviewed || Plan::build(&current, plan.mode, plan.remote).as_ref() != Ok(plan) {
        return Err("The target changed since the review. Scan it again before installing.".into());
    }
    for (index, step) in plan.steps.iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(format!(
                "Stopped after {index} completed step(s). Scan again before retrying."
            ));
        }
        let privilege = if step.elevated {
            plan.privilege
        } else {
            Privilege::Direct
        };
        let mut input = Zeroizing::new(Vec::new());
        if privilege == Privilege::Sudo && !password.is_empty() {
            input.extend_from_slice(password.as_bytes());
            input.push(b'\n');
        }
        emit(Progress::Step(index + 1, step.title));
        let result = crate::remote_desktop::setup::exec::stream_command(
            target.command(
                plan.windows,
                step.script.trim(),
                privilege,
                !input.is_empty(),
            ),
            Duration::from_secs(if step.elevated || plan.windows {
                600
            } else {
                30
            }),
            &input,
            (!password.is_empty()).then_some(password.as_str()),
            |line| emit(Progress::Output(line)),
        )
        .map_err(|error| format!("{} failed: {error}", step.title))?;
        if !result.status.success() {
            return Err(format!(
                "{} failed ({}). See the installation output for details.",
                step.title, result.status
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detected_platform_gates_install_commands() {
        let facts = Facts::parse(b"platform=linux\nid=ubuntu\narch=aarch64\nmanager=apt-get\nprivilege=sudo\ndocker=no\n").unwrap();
        let plan = Plan::build(&facts, Mode::Cli, true).unwrap();
        assert!(plan.accepts_password());
        assert!(plan.commands(true).next().unwrap().1.contains("'-S'"));
        assert!(Plan::build(
            &Facts {
                installed: true,
                ..facts
            },
            Mode::Cli,
            true
        )
        .is_err());
        let facts =
            Facts::parse(b"platform=windows\nid=windows\narch=ARM64\nmanager=winget\ndocker=no\n")
                .unwrap();
        assert!(Plan::build(&facts, Mode::Cli, false).is_err());
    }

    #[test]
    fn full_install_with_existing_cli_installs_and_verifies_the_engine() {
        let facts = Facts::parse(b"platform=linux\nid=debian\narch=aarch64\nmanager=apt-get\ninit=systemd\nprivilege=sudo\ndocker=yes\n").unwrap();
        let plan = Plan::build(&facts, Mode::Engine, true).unwrap();
        let commands = plan
            .commands(false)
            .map(|(_, command)| command)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(commands.contains("containerd.io docker-buildx-plugin docker-compose-plugin"));
        assert!(commands.contains("systemctl enable --now docker.service"));
        assert!(commands.contains("docker --host unix:///var/run/docker.sock version"));
        let existing = Facts {
            engine_installed: true,
            ..facts
        };
        let start = Plan::build(&existing, Mode::Engine, true).unwrap();
        assert_eq!(start.action, "Start Docker");
        assert!(!start
            .commands(false)
            .any(|(_, command)| command.contains("apt-get")));
    }

    #[test]
    fn desktop_is_only_offered_for_supported_local_windows_clients() {
        let facts = Facts::parse(
            b"platform=windows\nid=windows\narch=AMD64\nproduct_type=1\nbuild=22631\ndocker=no\n",
        )
        .unwrap();
        let plan = Plan::build(&facts, Mode::Engine, false).unwrap();
        assert!(plan
            .commands(false)
            .any(|(_, command)| command.contains("Get-AuthenticodeSignature")));
        assert!(Plan::build(&facts, Mode::Engine, true).is_err());
        assert!(Plan::build(
            &Facts {
                product_type: Some(3),
                ..facts
            },
            Mode::Engine,
            false
        )
        .is_err());
    }
}
