//! Detect installer capabilities and parse platform facts from the selected target.

use super::*;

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
case "$ID" in
    ubuntu|debian|raspbian) manager=apt-get ;;
    fedora|rhel|centos|rocky|almalinux|ol) manager=dnf ;;
    alpine) manager=apk ;;
    arch) manager=pacman ;;
    *) manager= ;;
esac
if [ -n "$manager" ] && command -v "$manager" >/dev/null 2>&1; then printf 'manager=%s\n' "$manager"; fi
if command -v docker >/dev/null 2>&1; then printf 'docker=yes\n'; else printf 'docker=no\n'; fi
if command -v dockerd >/dev/null 2>&1; then printf 'engine_binary=yes\n'; fi
state=absent
service_config=
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    service_config=/etc/systemd/system/docker.service.d
    printf 'init=systemd\n'
    case "$(systemctl show docker.service -p LoadState --value 2>/dev/null)" in
        loaded) state=installed ;;
        not-found) ;;
        *) state=unknown ;;
    esac
    case "$(systemctl show docker.socket -p LoadState --value 2>/dev/null)" in
        loaded) if [ "$state" = absent ]; then state=unknown; fi ;;
        not-found) ;;
        *) state=unknown ;;
    esac
    if systemctl is-active --quiet docker.service 2>/dev/null; then printf 'engine_running=yes\n'; fi
elif [ -d /run/openrc ] && command -v rc-service >/dev/null 2>&1; then
    service_config=/etc/conf.d/docker
    printf 'init=openrc\n'
    if [ -x /etc/init.d/docker ]; then state=installed; fi
    if rc-service docker status >/dev/null 2>&1; then printf 'engine_running=yes\n'; fi
fi
# A fresh install can start the daemon before verification and reuse old settings.
if [ "$state" = absent ]; then
    for path in /etc/docker/daemon.json "$service_config"; do
        if [ -e "$path" ] || [ -L "$path" ]; then state=unknown; fi
    done
fi
if [ "$state" = installed ]; then printf 'engine_installed=yes\n'; fi
if [ "$state" = unknown ] || { [ "$state" = absent ] && [ -S /var/run/docker.sock ]; } ||
    [ -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/docker.sock" ] ||
    [ -S "$HOME/.docker/desktop/docker.sock" ] || [ -S "$HOME/.docker/run/docker.sock" ] ||
    [ -e "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/docker.service" ]; then
    printf 'engine_conflict=yes\n'
fi
case ":$PATH:" in
    *:/usr/local/bin:*)
        if command -v curl >/dev/null 2>&1 && command -v tar >/dev/null 2>&1 &&
            command -v sha256sum >/dev/null 2>&1 && command -v install >/dev/null 2>&1 &&
            command -v mktemp >/dev/null 2>&1 && command -v ln >/dev/null 2>&1; then
            printf 'archive_tools=yes\n'
        fi
        ;;
esac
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

impl Facts {
    pub(super) fn parse(output: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(output);
        let mut fields = std::collections::BTreeMap::new();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            if fields.insert(key, value.trim()).is_some() {
                return None;
            }
        }
        let get = |key: &str| fields.get(key).copied().unwrap_or_default();
        let flag = |key: &str| match fields.get(key).copied() {
            Some("yes") => Some(true),
            Some("no") | None => Some(false),
            _ => None,
        };
        let windows = match get("platform") {
            "linux" => false,
            "windows" => true,
            _ => return None,
        };
        let engine_installed = flag("engine_installed")?;
        let engine_running = flag("engine_running")?;
        if windows != (get("id") == "windows") || (engine_running && !engine_installed) {
            return None;
        }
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
            ssh_binding: None,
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
            engine_installed,
            engine_binary: flag("engine_binary")?,
            engine_running,
            engine_conflict: flag("engine_conflict")?,
            archive_tools: flag("archive_tools")?,
        })
    }
}

fn scanned_facts(target: &Target, windows: bool, output: &[u8]) -> Option<Facts> {
    let mut facts = Facts::parse(output)?;
    facts.ssh_binding = target.binding();
    (facts.windows == windows).then_some(facts)
}

fn read(
    target: &Target,
    windows: bool,
    script: &str,
    cancel: &AtomicBool,
) -> Result<Output, String> {
    let mut command = target.command(windows, script, Privilege::Direct, false);
    command.stdin(std::process::Stdio::null());
    crate::docker::transport::capture::output(
        command,
        Duration::from_secs(15),
        Some(cancel),
        None,
    )
    .map_err(|error| error.to_string())
}

pub(in crate::docker::page::install) fn scan(target: &Target, cancel: &AtomicBool) -> Result<Facts, String> {
    let linux =
        (!cfg!(windows) || target.0.is_some()).then(|| read(target, false, LINUX_SCAN, cancel));
    if let Some(Ok(output)) = &linux {
        if output.status.success() {
            if let Some(facts) = scanned_facts(target, false, &output.stdout) {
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
                if let Some(facts) = scanned_facts(target, true, &output.stdout) {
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

#[test]
fn installation_scan_is_bound_to_the_profile_and_probe_platform() {
    let mut host: crate::config::SshRemoteHost = serde_json::from_str(
        r#"{"id":"test","name":"Test","host":"example.invalid"}"#,
    ).unwrap();
    let first = Target::new(Some(&host));
    host.port += 1;
    let second = Target::new(Some(&host));
    let probe = b"platform=linux\nid=debian\narch=x86_64\ndocker=no\n";
    let facts = scanned_facts(&first, false, probe).unwrap();
    assert_ne!(facts, scanned_facts(&second, false, probe).unwrap());
    assert_ne!(facts, scanned_facts(&Target::new(None), false, probe).unwrap());
    assert!(scanned_facts(&first, true, probe).is_none());
    let command = first.command(false, "docker --version", Privilege::Direct, false);
    let args: Vec<_> = command.get_args().collect();
    assert!(args.iter().any(|s| *s == "StrictHostKeyChecking=yes"));
    assert!(args.windows(2).any(|p| p[0] == "-S" && p[1] == "none"));
}

#[test]
fn existing_socket_or_unavailable_service_blocks_engine_changes_only() {
    let facts = Facts::parse(b"platform=linux\nid=debian\nversion=13\narch=x86_64\nmanager=apt-get\ninit=systemd\nprivilege=sudo\ndocker=no\nengine_conflict=yes\n").unwrap();
    assert!(Plan::build(&facts, Mode::Engine, true).is_err());
    assert!(Plan::build(&facts, Mode::Cli, true).is_ok());
}

#[test]
fn ambiguous_scan_cannot_select_an_install_plan() {
    let scan = "platform=linux\nid=debian\narch=x86_64\nprivilege=sudo\ndocker=no\n";
    for extra in ["docker=yes", "privilege=root", "engine_running=yes", "engine_installed=unknown"] {
        assert!(Facts::parse(format!("{scan}{extra}").as_bytes()).is_none());
    }
}

#[test]
fn retained_daemon_settings_only_block_new_engine_setup() {
    for (id, version, manager, init, path) in [
        ("debian", "13", "apt-get", "systemd", "/etc/systemd/system/docker.service.d"),
        ("alpine", "3.25.0", "apk", "openrc", "/etc/conf.d/docker"),
    ] {
        assert!(LINUX_SCAN.contains(path));
        let scan = format!("platform=linux\nid={id}\nversion={version}\nmanager={manager}\ninit={init}\narch=x86_64\nprivilege=root\n");
        let fresh = Facts::parse(format!("{scan}docker=no\nengine_conflict=yes").as_bytes()).unwrap();
        assert!(Plan::build(&fresh, Mode::Engine, false).is_err());
        assert!(Plan::build(&fresh, Mode::Cli, false).is_ok());
        let existing = Facts::parse(format!("{scan}docker=yes\nengine_installed=yes").as_bytes()).unwrap();
        assert_eq!(Plan::build(&existing, Mode::Engine, false).unwrap().action, "Start Docker");
    }
}
