//! Linux and Windows scripts for installing and verifying the Docker CLI.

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

pub(super) const STATIC_CLI: &str = r#"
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
