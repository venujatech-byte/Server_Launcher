#!/usr/bin/env python3
"""Parse the installer's embedded shell/PowerShell scripts. Never install anything."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


RAW = re.compile(
    r"\bconst\s+(?P<name>[A-Z][A-Z_0-9]*)\s*:\s*&str\s*=\s*"
    r'r(?P<hashes>#+)"(?P<source>.*?)"(?P=hashes)\s*;',
    re.DOTALL,
)
COOKED = re.compile(r'"(?:[^"\\\n]|\\.)*"')
SHELL_START = re.compile(
    r"^(?:apt-get|apk|dnf|pacman|zypper|rpm|systemctl|rc-update|rc-service|docker)"
    r"\s"
)
REQUIRED = {"APT_REPO", "STATIC_CLI", "WINDOWS_SCAN", "LINUX_SCAN"}


def scripts(backend: Path):
    for path in sorted(backend.rglob("*.rs")):
        if path.name == "tests.rs" or path.stem.endswith("_tests"):
            continue
        source = path.read_text(encoding="utf-8")
        for match in RAW.finditer(source):
            name = match["name"]
            text = match["source"].strip()
            line = source.count("\n", 0, match.start()) + 1
            shell = "ps1" if re.search(r"(?m)^\s*\$ErrorActionPreference\b", text) else "sh"
            yield name, f"{path.name}:{line}", shell, text
        # Find inline shell recipes outside raw-string bodies, not button labels.
        stripped = RAW.sub(lambda item: "\n" * item[0].count("\n"), source)
        for match in COOKED.finditer(stripped):
            if not SHELL_START.match(match[0][1:]):
                continue
            text = json.loads(match[0])
            yield f"INLINE_{match.start()}", f"{path.name}:inline", "sh", text


def check(root: Path, pwsh: str | None) -> None:
    backend = root / "shared" / "docker" / "page" / "install" / "backend"
    records = list(scripts(backend))
    found = {name for name, *_ in records}
    missing = REQUIRED - found
    if missing:
        raise SystemExit(f"Expected installer constants were not found: {sorted(missing)}")
    shells = [[path] for shell in ("sh", "dash") if (path := shutil.which(shell))]
    if (busybox := shutil.which("busybox")) is not None:
        shells.append([busybox, "sh"])
    if not shells:
        raise SystemExit("At least one POSIX shell is required for syntax checks.")
    with tempfile.TemporaryDirectory(prefix="docker-installer-syntax-") as directory:
        d = Path(directory)
        for name, location, language, source in records:
            file = d / f"{name}.{language}"
            file.write_text(source + "\n", encoding="utf-8")
            if language == "sh":
                for cmd in shells:
                    subprocess.run([*cmd, "-n", str(file)], check=True)
                print(f"POSIX syntax OK: {name} ({location})")
        windows = [x for x in records if x[2] == "ps1"]
        if not pwsh:
            print(f"PowerShell syntax NOT CHECKED: {len(windows)} scripts (pwsh not found)")
            return
        parser = """
$ErrorActionPreference = 'Stop'
$failed = $false
Get-ChildItem -LiteralPath $env:SL_INSTALL_SYNTAX_DIR -Filter '*.ps1' | ForEach-Object {
    $tokens = $null; $errors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($_.FullName, [ref]$tokens, [ref]$errors)
    if ($errors.Count) {
        $failed = $true
        $errors | ForEach-Object { Write-Output $_.ToString() }
    } else {
        Write-Output ('PowerShell syntax OK: ' + $_.BaseName)
    }
}
if ($failed) { exit 1 }
"""
        subprocess.run(
            [pwsh, "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", parser],
            check=True,
            env={**os.environ, "SL_INSTALL_SYNTAX_DIR": str(d), "POWERSHELL_TELEMETRY_OPTOUT": "1"},
        )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2])
    p.add_argument("--pwsh", default=shutil.which("pwsh"))
    args = p.parse_args()
    check(args.root, args.pwsh)
