//! Linux and Windows scripts for installing and verifying the Docker CLI.

pub(super) fn check_apt(facts: &super::Facts) -> Result<(), &'static str> {
    let arch = facts.arch.as_str();
    let supported = match (facts.id.as_str(), facts.version.as_str()) {
        ("ubuntu", "22.04" | "24.04" | "26.04") => {
            matches!(arch, "x86_64" | "aarch64" | "armv7l" | "ppc64le" | "s390x")
        }
        // Stonking's stable repository does not publish Power or IBM Z packages.
        ("ubuntu", "26.10") => matches!(arch, "x86_64" | "aarch64" | "armv7l"),
        ("debian", "12" | "13") => matches!(arch, "x86_64" | "aarch64" | "armv7l" | "ppc64le"),
        ("raspbian", "12" | "13") => matches!(arch, "armv7l" | "aarch64"),
        _ => false,
    };
    supported.then_some(()).ok_or("Review Docker’s supported APT releases and CPU architectures before installing.")
}

pub(super) const APT_REPO: &str = r#"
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
case "$distro:$VERSION_ID:$suite" in
    ubuntu:22.04:jammy|ubuntu:24.04:noble|ubuntu:26.04:resolute|ubuntu:26.10:stonking|debian:12:bookworm|debian:13:trixie) ;;
    *) printf '%s\n' 'Unsupported APT release codename.' >&2; exit 1 ;;
esac
arch=$(dpkg --print-architecture)
case "$(uname -m):$arch" in
    x86_64:amd64|aarch64:arm64|aarch64:armhf|armv7l:armhf|ppc64le:ppc64el|s390x:s390x) ;;
    *) printf '%s\n' 'Unsupported Docker package architecture.' >&2; exit 1 ;;
esac
repo="https://download.docker.com/linux/$distro"
key=/etc/apt/keyrings/docker.asc
source=/etc/apt/sources.list.d/docker.sources
legacy=/etc/apt/sources.list.d/docker.list
digest=1500c1f56fa9e26b9b8f42452a553675796ade0807cdce11975eb98170b3a570
if [ -e "$key" ] || [ -L "$key" ]; then
    [ -f "$key" ] && [ ! -L "$key" ] || exit 1
    printf '%s  %s\n' "$digest" "$key" | sha256sum -c -
fi
if apt-cache policy docker-ce-cli | grep -Fq "$repo $suite/stable $arch Packages"; then exit 0; fi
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
    printf '%s  %s\n' "$digest" "$tmp" | sha256sum -c -
    chmod 0644 "$tmp"
    ln -- "$tmp" "$key"
    rm -f -- "$tmp"
    trap - EXIT
fi
tmp=$(mktemp /etc/apt/sources.list.d/docker.sources.XXXXXX)
trap 'rm -f -- "$tmp"' EXIT
printf 'Types: deb\nURIs: %s\nSuites: %s\nComponents: stable\nArchitectures: %s\nSigned-By: %s\n' "$repo" "$suite" "$arch" "$key" > "$tmp"
chmod 0644 "$tmp"
ln -- "$tmp" "$source"
"#;

pub(super) fn check_alpine(version: &str) -> Result<(), &'static str> {
    // Alpine community is maintained only until the next stable release.
    let (branch, patch) = version.rsplit_once('.').unwrap_or(("", ""));
    if version == "3.25" || (branch == "3.25" && patch.parse::<u16>().is_ok()) {
        Ok(())
    } else {
        Err("Check Docker package availability on a maintained Alpine community branch.")
    }
}

pub(super) const STATIC_CLI: &str = r#"
arch=$(uname -m)
case "$arch" in
    x86_64) expected=dad5400a24569ff4c5e2c37365016d1e77923fbcd28889af17016c5789c529f4 ;;
    aarch64) expected=c3d7cb4ea087a2259ff8f472a19d23ba09446a2f680ae0be8fa1ff6a5959e02b ;;
    *) exit 1 ;;
esac
[ ! -e /usr/local/bin/docker ] && [ ! -L /usr/local/bin/docker ] || exit 1
archive=docker-cli_29.10.2.tgz
base="https://download.docker.com/linux/static/stable/$arch"
tmp=$(mktemp -d)
dest=
trap 'rm -rf -- "$tmp"; if [ -n "$dest" ]; then rm -f -- "$dest"; fi' EXIT
cd "$tmp"
printf '%s\n' 'Downloading the Docker CLI archive and checksum…'
curl --proto '=https' --proto-redir '=https' -fsSL "$base/$archive" -o "$archive"
curl --proto '=https' --proto-redir '=https' -fsSL "$base/$archive.sha256" -o checksum
read -r published filename < checksum
[ "$published" = "$expected" ]
printf '%s  %s\n' "$expected" "$archive" | sha256sum -c -
tar -xzf "$archive" bin/docker
[ -d /usr/local/bin ] || install -d -m 0755 /usr/local/bin
dest=$(mktemp /usr/local/bin/docker.XXXXXX)
install -m 0755 bin/docker "$dest"
ln -T -- "$dest" /usr/local/bin/docker
"#;

pub(super) const WINGET_INSTALL: &str = r#"
$ErrorActionPreference = 'Stop'
winget.exe install --id Docker.DockerCLI --exact --source winget --scope user --silent --disable-interactivity --accept-package-agreements --accept-source-agreements
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
"#;
pub(super) const WINDOWS_VERIFY: &str = r#"
$ErrorActionPreference = 'Stop'
$cli = Get-Command docker.exe -ErrorAction SilentlyContinue
if ($cli) { & $cli.Source --version; exit $LASTEXITCODE }
$link = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Links\docker.exe'
& $link --version
exit $LASTEXITCODE
"#;
