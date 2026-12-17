//! Full Engine plans using Docker's package repositories or Desktop installer.

use super::{Facts, Mode, Plan, Privilege, Step, APT_REPO};

pub(super) fn rpm_steps(facts: &Facts, mode: Mode) -> Result<[Step; 2], &'static str> {
    let (major, minor) = facts.version.split_once('.').unwrap_or((&facts.version, "0"));
    let arch = facts.arch.as_str();
    let standard = matches!(arch, "x86_64" | "aarch64");
    let supported = match (facts.id.as_str(), major) {
        ("fedora", "44") => standard || arch == "ppc64le",
        ("fedora", "45") => standard,
        ("centos", "9" | "10") => {
            facts.name.to_ascii_lowercase().contains("stream") && (standard || arch == "ppc64le")
        }
        ("rhel", "8" | "9" | "10") => standard || arch == "s390x",
        ("rocky" | "almalinux" | "ol", "8" | "9" | "10") => standard,
        _ => false,
    };
    if !supported || minor.parse::<u16>().is_err() {
        return Err("Review Docker’s supported RPM releases and CPU architectures before installing.");
    }
    let (title, script) = match mode {
        Mode::Cli => ("Install Docker CLI", RPM_CLI),
        Mode::Engine => ("Install Docker Engine and plugins", RPM_INSTALL),
    };
    Ok([
        Step {
            title: "Configure Docker’s RPM repository and verify its signing key",
            script: RPM_REPO,
            elevated: true,
        },
        Step { title, script, elevated: true },
    ])
}

const RPM_REPO: &str = r#"
. /etc/os-release
case "$ID" in
    fedora|rhel|centos|rocky) distro=$ID ;;
    almalinux) distro=alma ;;
    ol) distro=oracle ;;
    *) exit 1 ;;
esac
for package in docker docker-cli docker-client docker-client-latest docker-common docker-latest docker-latest-logrotate docker-logrotate docker-selinux docker-engine-selinux docker-engine podman-docker moby-engine; do
    if rpm -q "$package" >/dev/null 2>&1; then
        printf 'Conflicting package %s is installed. Review the distribution instructions before replacing it.\n' "$package" >&2
        exit 1
    fi
done
base="https://download.docker.com/linux/$distro"
if ! command -v curl >/dev/null 2>&1; then dnf -y install ca-certificates curl; fi
if ! command -v gpg >/dev/null 2>&1; then dnf -y install gnupg2; fi
if ! command -v cmp >/dev/null 2>&1; then dnf -y install diffutils; fi
tmp=$(mktemp -d)
staged=
trap 'rm -rf -- "$tmp"; if [ -n "$staged" ]; then rm -f -- "$staged"; fi' EXIT
curl --proto '=https' --proto-redir '=https' -fsSL "$base/gpg" -o "$tmp/gpg"
fingerprints=$(gpg --homedir "$tmp" --batch --with-colons --show-keys "$tmp/gpg" | awk -F: '
    $1 == "pub" { primary = 1 }
    $1 == "fpr" && primary { print $10; primary = 0 }
')
if [ "$fingerprints" != 060A61C51B558A7F742B77AAC52FEB6B621E9F35 ]; then
    printf '%s\n' 'Docker RPM signing-key fingerprint did not match the documented key.' >&2
    exit 1
fi
key=/etc/pki/rpm-gpg/RPM-GPG-KEY-docker-engine
install -d -m 0755 /etc/pki/rpm-gpg
if [ -e "$key" ] || [ -L "$key" ]; then
    [ -f "$key" ] && [ ! -L "$key" ] && cmp -s "$tmp/gpg" "$key" || { printf '%s\n' 'A different Docker RPM key is already configured.' >&2; exit 1; }
else
    staged=$(mktemp /etc/pki/rpm-gpg/docker-engine.XXXXXX)
    install -m 0644 "$tmp/gpg" "$staged"
    ln -- "$staged" "$key"
    rm -f -- "$staged"
    staged=
fi
repo=/etc/yum.repos.d/docker-ce.repo
curl --proto '=https' --proto-redir '=https' -fsSL "$base/docker-ce.repo" -o "$tmp/docker-ce.repo"
if [ -e "$repo" ] || [ -L "$repo" ]; then
    [ -f "$repo" ] && [ ! -L "$repo" ] && cmp -s "$tmp/docker-ce.repo" "$repo" || {
        printf '%s\n' 'Review the existing Docker RPM repository before continuing.' >&2
        exit 1
    }
else
    staged=$(mktemp /etc/yum.repos.d/docker-ce.XXXXXX)
    install -m 0644 "$tmp/docker-ce.repo" "$staged"
    ln -- "$staged" "$repo"
fi
"#;

const RPM_CLI: &str = r#"
dnf -y --setopt=obsoletes=0 --setopt=docker-ce-stable.gpgcheck=1 \
    --setopt=docker-ce-stable.gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-docker-engine \
    install docker-ce-cli
"#;

const RPM_INSTALL: &str = r#"
. /etc/os-release
if [ "$ID" != fedora ] && [ "$ID" != centos ]; then
    for package in podman runc; do
        if rpm -q "$package" >/dev/null 2>&1; then
            printf 'Review conflicting package %s before installing Docker Engine.\n' "$package" >&2
            exit 1
        fi
    done
fi
dnf -y --setopt=obsoletes=0 --setopt=docker-ce-stable.gpgcheck=1 \
    --setopt=docker-ce-stable.gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-docker-engine \
    install docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
"#;

const VERIFY_ENGINE: &str = r#"
unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS_VERIFY DOCKER_CERT_PATH DOCKER_CONFIG DOCKER_TLS DOCKER_API_VERSION DOCKER_DEFAULT_PLATFORM BUILDX_BUILDER BUILDKIT_HOST
docker --host unix:///var/run/docker.sock version
os=$(docker --host unix:///var/run/docker.sock info --format '{{.OSType}}')
test "$os" = linux
"#;

const VERIFY_PLUGINS: &str = r#"
unset DOCKER_HOST DOCKER_CONTEXT DOCKER_TLS_VERIFY DOCKER_CERT_PATH DOCKER_CONFIG DOCKER_TLS DOCKER_API_VERSION DOCKER_DEFAULT_PLATFORM BUILDX_BUILDER BUILDKIT_HOST
docker --host unix:///var/run/docker.sock compose version
docker --host unix:///var/run/docker.sock buildx version
"#;

const WINDOWS_WSL: &str = r#"
$ErrorActionPreference = 'Stop'
$server = Get-Service -Name LanmanServer
if ($server.StartType -ne 'Automatic') { throw 'Docker Desktop requires the Server (LanmanServer) service set to Automatic.' }
$ram = (Get-CimInstance Win32_PhysicalMemory | Measure-Object Capacity -Sum).Sum
if ($ram -and $ram -lt 8GB) { throw 'Docker Desktop requires at least 8 GB of memory.' }
if (!(Get-CimInstance Win32_ComputerSystem).HypervisorPresent) {
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    if ($cpu.Architecture -eq 9 -and ($cpu.VirtualizationFirmwareEnabled -eq $false -or $cpu.SecondLevelAddressTranslationExtensions -eq $false)) {
        throw 'WSL 2 requires hardware virtualization and SLAT. Check the firmware or VM settings.'
    }
}
$wsl = Join-Path $env:SystemRoot 'System32\wsl.exe'
if (!(Test-Path -LiteralPath $wsl -PathType Leaf)) { throw 'Install the Windows Subsystem for Linux before continuing.' }
function Get-WslSetup {
    # Windows PowerShell 5.1 can otherwise terminate on expected native probe stderr.
    $ErrorActionPreference = 'Continue'
    & $wsl --status 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0) { return '--install --no-distribution' }
    $output = (& $wsl --version 2>$null | Out-String) -replace '\x00', ''
    if ($LASTEXITCODE -ne 0 -or $output -notmatch '^\s*[^:\r\n：]+[:：]\s*(\d+\.\d+\.\d+(?:\.\d+)?)' -or [version]$Matches[1] -lt [version]'2.1.5') {
        return '--update'
    }
}
$wslArgs = Get-WslSetup
if ($wslArgs) {
    $setup = Start-Process -FilePath $wsl -Verb RunAs -ArgumentList $wslArgs -Wait -PassThru
    if ($setup.ExitCode -ne 0 -or (Get-WslSetup)) {
        throw 'WSL 2 is not ready. Complete Windows setup, restart if prompted, and retry Docker Desktop installation.'
    }
}
& $wsl --version
exit $LASTEXITCODE
"#;

const WINDOWS_INSTALL: &str = r#"
$ErrorActionPreference = 'Stop'
$arch = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITEW6432')
if (!$arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
$arch = switch ($arch) {
    'AMD64' { 'amd64' }
    'x64' { 'amd64' }
    'ARM64' { 'arm64' }
    default { throw 'This architecture is unsupported.' }
}
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('docker-desktop-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $file = Join-Path $tmp 'Docker Desktop Installer.exe'
    'Downloading Docker Desktop from Docker…'
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -UseBasicParsing -Uri "https://desktop.docker.com/win/main/$arch/Docker%20Desktop%20Installer.exe" -OutFile $file
    $signature = Get-AuthenticodeSignature -FilePath $file
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch '(?:^|,\s*)(?:CN|O)\s*=\s*"?Docker(?:,\s*|\s+)Inc\.?"?(?:,|$)') {
        throw 'The Docker Desktop installer did not have the expected valid publisher signature.'
    }
    'Installing Docker Desktop for the current user…'
    $setup = Start-Process -FilePath $file -ArgumentList @('install', '--user', '--backend=wsl-2') -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "Docker Desktop installer exited with code $($setup.ExitCode)." }
} finally {
    Remove-Item -LiteralPath $tmp -Recurse -Force
}
"#;

const WINDOWS_START_VERIFY: &str = r#"
$ErrorActionPreference = 'Stop'
$desktop = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\DockerDesktop\Docker Desktop.exe'),
    (Join-Path $env:ProgramFiles 'Docker\Docker\Docker Desktop.exe')
) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$desktop) { throw 'Docker Desktop was not found in its documented install locations.' }
$cli = Join-Path (Split-Path -Parent $desktop) 'resources\bin\docker.exe'
if (!(Test-Path -LiteralPath $cli)) { throw 'Docker Desktop did not provide docker.exe.' }
Remove-Item Env:DOCKER_HOST,Env:DOCKER_CONTEXT,Env:DOCKER_TLS_VERIFY,Env:DOCKER_CERT_PATH,Env:DOCKER_CONFIG,Env:DOCKER_TLS,Env:DOCKER_API_VERSION,Env:DOCKER_DEFAULT_PLATFORM,Env:BUILDX_BUILDER,Env:BUILDKIT_HOST -ErrorAction SilentlyContinue
'Starting Docker Desktop. Review and accept its agreement in the Desktop window if prompted.'
Start-Process -FilePath $desktop
function Test-DesktopReady {
    $ErrorActionPreference = 'Continue'
    $os = & $cli --context desktop-linux info --format '{{.OSType}}' 2>$null | Out-String
    return ($LASTEXITCODE -eq 0 -and $os.Trim() -eq 'linux')
}
$deadline = (Get-Date).AddMinutes(3)
do {
    if (Test-DesktopReady) {
        & $cli --context desktop-linux version
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        & $cli --context desktop-linux compose version
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
        & $cli --context desktop-linux buildx version
        exit $LASTEXITCODE
    }
    Start-Sleep -Seconds 3
} while ((Get-Date) -lt $deadline)
throw 'Docker Desktop did not report a running Linux Engine. Finish its setup, then refresh Docker.'
"#;

pub(super) fn plan(facts: &Facts, remote: bool) -> Result<Plan, &'static str> {
    let mut plan = Plan {
        mode: Mode::Engine,
        remote,
        method: "",
        action: "Install Docker",
        note: "Installs Docker Engine, the CLI, containerd, Compose, and Buildx. Starts Docker and enables it at boot.",
        windows: facts.windows,
        privilege: Privilege::Direct,
        steps: Vec::new(),
    };
    let step = |title, script, elevated| Step {
        title,
        script,
        elevated,
    };
    if facts.windows {
        if remote {
            return Err("Docker Desktop requires a local Windows session. Use a Linux target for Docker management over SSH.");
        }
        if facts.product_type != Some(1) {
            return Err("Docker Desktop requires Windows 10 or 11. Windows Server needs a Linux VM or a Linux SSH target.");
        }
        if !facts.supported_windows_arch() {
            return Err("This Windows architecture requires manual setup.");
        }
        // 19045 is Windows 10 22H2, not a common minimum for all later Windows releases.
        if !matches!(facts.windows_build, Some(19045 | 22631..)) {
            return Err("This Windows release is too old for the documented Docker Desktop setup.");
        }
        plan.method = "Docker Desktop · WSL 2";
        plan.note = "Sets up WSL 2 as needed and verifies a running Linux Engine. Windows may request elevation or a restart. Review Docker’s agreement in the Desktop window.";
        plan.steps
            .push(step("Check or prepare WSL 2", WINDOWS_WSL, false));
        if facts.engine_installed {
            plan.action = "Start Docker Desktop";
        } else {
            plan.steps.push(step(
                "Download and install Docker Desktop",
                WINDOWS_INSTALL,
                false,
            ));
        }
        plan.steps.push(step(
            "Start and verify Docker Desktop",
            WINDOWS_START_VERIFY,
            false,
        ));
        return Ok(plan);
    }

    let start = match facts.init.as_str() {
        "systemd" => "systemctl enable --now docker.service",
        "openrc" => "rc-update add docker default\nif ! rc-service docker status >/dev/null 2>&1; then rc-service docker start; fi",
        _ => return Err("Automatic Docker Engine installation requires a running systemd or Alpine OpenRC host."),
    };
    plan.privilege = facts
        .privilege
        .ok_or("Starting Docker Engine requires root, sudo, or noninteractive doas.")?;
    if facts.engine_installed {
        if facts.engine_running {
            return Err("The Docker service is already running. Check the selected context or socket access, then refresh.");
        }
        if !facts.installed {
            return Err("The Docker service is installed. Install the CLI before starting it.");
        }
        plan.method = "Existing Docker Engine";
        plan.action = "Start Docker";
        plan.note = "Starts the existing Engine and verifies its local socket.";
        let start = if facts.init == "systemd" {
            "systemctl start docker.service"
        } else {
            "rc-service docker start"
        };
        plan.steps.push(step("Start Docker Engine", start, true));
        plan.steps.push(step(
            "Verify the running Docker Engine",
            VERIFY_ENGINE,
            true,
        ));
        return Ok(plan);
    }
    if facts.engine_binary {
        return Err("A Docker daemon binary is installed without a recognized service. Review the existing installation before continuing.");
    }

    match (facts.id.as_str(), facts.manager.as_str(), facts.init.as_str()) {
        ("ubuntu" | "debian" | "raspbian", "apt-get", "systemd") => {
            super::cli::check_apt(facts)?;
            plan.method = "Docker Engine · official APT repository";
            plan.steps.extend([
                step("Refresh APT indexes", "apt-get update", true),
                step("Configure Docker’s signed APT repository", APT_REPO, true),
                step("Install Docker Engine and plugins", "apt-get update\nDEBIAN_FRONTEND=noninteractive apt-get install -y --no-remove docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin", true),
            ]);
        }
        ("fedora" | "rhel" | "centos" | "rocky" | "almalinux" | "ol", "dnf", "systemd") => {
            plan.method = "Docker Engine · official RPM repository";
            plan.steps.extend(rpm_steps(facts, Mode::Engine)?);
        }
        ("arch", "pacman", "systemd") if facts.arch == "x86_64" => {
            // Never refresh the package database without upgrading, or upgrade the whole host.
            plan.method = "Docker Engine · Arch Linux packages";
            plan.steps.push(step(
                "Install Docker Engine and plugins",
                "pacman -S --needed --noconfirm docker docker-buildx docker-compose",
                true,
            ));
        }
        ("alpine", "apk", "openrc") => {
            super::cli::check_alpine(&facts.version)?;
            plan.method = "Docker Engine · Alpine community packages";
            plan.steps.extend([
                step("Refresh APK indexes", "apk update", true),
                step("Install Docker Engine and plugins", "apk add docker docker-openrc docker-cli-compose docker-cli-buildx", true),
            ]);
        }
        _ => return Err("This distribution needs manual Docker Engine installation. See Docker’s platform instructions."),
    }
    plan.steps.extend([
        step("Start Docker Engine and enable it at boot", start, true),
        step("Verify the running Docker Engine", VERIFY_ENGINE, true),
        step("Verify Compose and Buildx", VERIFY_PLUGINS, true),
    ]);
    Ok(plan)
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
