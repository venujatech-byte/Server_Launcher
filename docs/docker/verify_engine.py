"""Opt-in CLI smoke test for a disposable local and SSH Docker engine."""

import argparse
import io
import json
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tarfile
import uuid
from contextlib import ExitStack
from tempfile import TemporaryDirectory


OVERRIDES = {"DOCKER_HOST", "DOCKER_CONTEXT", "DOCKER_TLS_VERIFY", "DOCKER_CERT_PATH", "DOCKER_CONFIG"}
BASE = "nginx:alpine"


class Docker:
    def __init__(self, label, context, ssh=None):
        self.label = label
        self.context = context
        self.command = ["docker", "--context", context]
        self.ssh = ssh

    def run(self, *args, data=None, blocked=False, missing_image_ok=False):
        argv = self.command + list(args)
        env = {key: value for key, value in os.environ.items() if key not in OVERRIDES}
        if self.ssh:
            argv = self.ssh + ["env " + " ".join(f"-u {key}" for key in sorted(OVERRIDES)) + " " + shlex.join(argv)]
        stdin = {"stdin": subprocess.DEVNULL} if data is None else {"input": data}
        result = subprocess.run(argv, capture_output=True, env=env, timeout=300, **stdin)
        if blocked and result.returncode == 1:
            return result.stderr
        if missing_image_ok and result.returncode == 1 and b"No such image:" in result.stderr:
            return result.stdout
        if blocked or result.returncode:
            reason = result.stderr.decode(errors="replace").strip()
            raise RuntimeError(f"{self.label}: {' '.join(args[:3])}: {reason or f'exit {result.returncode}'}")
        return result.stdout

    def inspect(self, kind, name):
        return json.loads(self.run(kind, "inspect", name))[0]

    def check(self):
        local = self.run("context", "inspect", "--format", "{{.Endpoints.docker.Host}}", "--", self.context).decode().strip()
        if not (local.startswith("unix:///") or not self.ssh and local.startswith("npipe:////./pipe/")):
            raise RuntimeError(f"{self.label}: the context must point to a socket on its own machine")
        # Buildx binds its default builder to the explicitly selected socket.
        self.command = ["docker", "--host", local]
        info = json.loads(self.run("info", "--format", "{{json .}}"))
        if info["OSType"] != "linux" or not info.get("ID"):
            raise RuntimeError(f"{self.label}: a Linux container engine with an engine ID is required")
        print(f"{self.label}: Docker {info['ServerVersion']}, {info['OSType']}/{info['Architecture']}")
        for plugin in ("buildx", "compose"):
            print(f"{self.label}: {self.run(plugin, 'version').decode().strip()}")
        return info["ID"]


def want(condition, message):
    if not condition:
        raise RuntimeError(message)


def make_context():
    archive = io.BytesIO()
    with tarfile.open(fileobj=archive, mode="w") as output:
        files = {"Dockerfile": f"FROM {BASE}\nCOPY index.html /usr/share/nginx/html/index.html\n", "index.html": "Server Launcher disposable test\n"}
        for name, content in files.items():
            data = content.encode()
            entry = tarfile.TarInfo(name)
            entry.size = len(data)
            entry.mode = 0o644
            output.addfile(entry, io.BytesIO(data))
    return archive.getvalue()


def smoke(local, remote, registry):
    scope = f"slcheck-{uuid.uuid4().hex[:12]}"
    tag, container, volume, network = (f"{scope}:built", f"{scope}-web", f"{scope}-data", f"{scope}-net")
    project = f"{scope}-compose"
    print(f"Fixture ID: {scope}")
    context = make_context()
    with ExitStack() as cleanup, TemporaryDirectory(prefix=scope) as folder:
        for engine in (local, remote):
            engine.run("image", "pull", BASE)
            build = ("buildx", "build", "--builder", "default", "--progress", "plain", "--tag", tag)
            cleanup.callback(engine.run, "image", "rm", tag, missing_image_ok=True)
            if b"--check" in engine.run("buildx", "build", "--help").split():
                engine.run(*build, "--check", "--", "-", data=context)
                want(not engine.run("image", "ls", "--quiet", "--filter", f"reference={tag}").strip(),
                     f"{engine.label}: checking the Dockerfile loaded the fixture image")
                print(f"{engine.label}: Dockerfile check did not load the fixture image")
            else:
                print(f"{engine.label}: Buildx does not support --check")
            engine.run(*build, "--load", "--", "-", data=context)
            engine.run("volume", "create", volume)
            cleanup.callback(engine.run, "volume", "rm", volume)
            engine.run("network", "create", network)
            cleanup.callback(engine.run, "network", "rm", network)
            engine.run("container", "create", "--name", container, "--label", f"slcheck.target={engine.label}",
                       "--mount", f"type=volume,src={volume},dst=/fixture", "--network", network, tag)
            cleanup.callback(engine.run, "container", "rm", "--force", container)
            engine.run("container", "start", container)
            page = engine.run("container", "exec", container, "cat", "/usr/share/nginx/html/index.html")
            want(b"Server Launcher disposable test" in page, f"{engine.label}: built page was not served by the container")
            engine.run("container", "logs", container)
            engine.run("stats", "--no-stream", "--format", "{{json .}}", container)
            engine.run("container", "pause", container)
            engine.run("container", "unpause", container)
            engine.run("container", "restart", container)
            engine.run("network", "rm", network, blocked=True)
            engine.inspect("network", network)
            engine.run("container", "stop", container)
            engine.run("volume", "rm", volume, blocked=True)
            want(engine.inspect("volume", volume)["Name"] == volume, f"{engine.label}: attached volume disappeared")
            print(f"{engine.label}: build, lifecycle, logs, stats, exec and attachment guards passed")

        for engine in (local, remote):
            labels = engine.inspect("container", container)["Config"]["Labels"]
            want(labels["slcheck.target"] == engine.label, f"{engine.label}: identical container names resolved to the wrong engine")
        print("Identical resources remained isolated on distinct engines")

        compose = json.dumps({"services": {"web": {"image": tag, "volumes": ["data:/fixture"]}}, "volumes": {"data": {}}}).encode()
        for engine in (local, remote):
            args = ("compose", "--project-name", project, "--file", "-")
            engine.run(*args, "config", "--quiet", data=compose)
            want(not engine.run("ps", "-aq", "--filter", f"label=com.docker.compose.project={project}").strip(), "Compose validation created a container")
            cleanup.callback(engine.run, *args, "down", "--volumes", data=compose)
            engine.run(*args, "up", "--detach", data=compose)
            engine.run(*args, "logs", data=compose)
            engine.run(*args, "stop", data=compose)
            engine.run(*args, "restart", data=compose)
            engine.run(*args, "down", data=compose)
            engine.inspect("volume", f"{project}_data")
            print(f"{engine.label}: Compose validation and lifecycle preserved its volume")

        archive = Path(folder) / "image.tar"
        archive_tag = f"{scope}:archive"
        local.run("image", "tag", tag, archive_tag)
        cleanup.callback(local.run, "image", "rm", archive_tag, missing_image_ok=True)
        archive.write_bytes(local.run("image", "save", archive_tag))
        local_id = local.inspect("image", tag)["Id"]
        remote.run("image", "load", data=archive.read_bytes())
        cleanup.callback(remote.run, "image", "rm", archive_tag, missing_image_ok=True)
        want(remote.inspect("image", archive_tag)["Id"] == local_id, "archive image ID differs after loading")
        print("Image archive round trip preserved the verified image ID")

        destination = f"{registry}/{scope}:built"
        local.run("image", "tag", tag, destination)
        cleanup.callback(local.run, "image", "rm", destination, missing_image_ok=True)
        local.run("image", "push", destination)
        remote.run("image", "pull", destination)
        cleanup.callback(remote.run, "image", "rm", destination, missing_image_ok=True)
        want(remote.inspect("image", destination)["Id"] == local_id, "registry image ID differs after pulling")
        print(f"Registry round trip passed. Retire fixture repository {registry}/{scope} with the registry fixture.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local-context", required=True)
    parser.add_argument("--ssh", required=True, metavar="USER@HOST")
    parser.add_argument("--ssh-port", required=True, type=int)
    parser.add_argument("--ssh-key", required=True, type=Path)
    parser.add_argument("--ssh-context", required=True)
    parser.add_argument("--registry", required=True, help="pre-authorized disposable registry host and optional namespace")
    parser.add_argument("--disposable", action="store_true", help="confirm both engines and the registry are test fixtures")
    args = parser.parse_args()
    registry = args.registry.rstrip("/")
    host = registry.split("/")[0]
    if (not 1 <= args.ssh_port <= 65535 or not args.ssh_key.is_file()
            or not re.fullmatch(r"[A-Za-z0-9_.-]+@[A-Za-z0-9_.-]+", args.ssh)
            or not re.fullmatch(r"[a-z0-9.-]+(?::[0-9]+)?(?:/[a-z0-9._-]+)*", registry)
            or not ("." in host or ":" in host)):
        parser.error("supply a valid SSH login, port, key and explicit private registry hostname")
    if not args.disposable:
        parser.error("pass --disposable only for confirmed disposable fixtures")
    ssh = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o",
           "IdentitiesOnly=yes", "-o", "ConnectTimeout=10", "-p", str(args.ssh_port), "-i", str(args.ssh_key), "--", args.ssh]
    local = Docker("local", args.local_context)
    remote = Docker("ssh", args.ssh_context, ssh)
    try:
        want(local.check() != remote.check(), "the socket contexts must resolve to different engines")
        smoke(local, remote, registry)
    except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
        print(error, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
