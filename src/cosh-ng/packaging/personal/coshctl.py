#!/usr/bin/env python3
"""Install and switch personal cosh builds without changing the login shell."""

import argparse
import fcntl
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

REPO = "casparant/anolisa"
VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)-caspar\.(\d+)")
TAG = re.compile(r"cosh-caspar-v(\d+\.\d+\.\d+)-(\d+)")
LIB = "libexec/anolisa/cosh-ng"
COMMANDS = ("cosh", "coshctl")
MAX_BYTES = 512 * 1024 * 1024


def version_key(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"invalid personal version: {version}")
    return tuple(map(int, match.groups()))


def host():
    system = {"Darwin": "macos", "Linux": "linux"}.get(platform.system())
    arch = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "x86_64"}.get(platform.machine())
    if not system or not arch:
        raise ValueError("unsupported host")
    return f"{system}-{arch}"


def filename(version):
    return f"cosh-ng-{version}-{host()}.tar.gz"


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            sha.update(block)
    return sha.hexdigest()


def fetch(url, destination):
    subprocess.run(
        ["curl", "--disable", "--fail", "--silent", "--show-error", "--location",
         "--proto", "=https", "--proto-redir", "=https", "--retry", "2",
         "--connect-timeout", "10", "--max-time", "180",
         "--max-filesize", str(MAX_BYTES), "--output", str(destination), url],
        check=True,
    )


def download(requested, directory, current=None):
    # Personal builds are prereleases and must not compete with upstream /latest.
    index = directory / "releases.json"
    fetch(f"https://api.github.com/repos/{REPO}/releases?per_page=100", index)
    releases = {}
    for release in json.loads(index.read_text()):
        match = TAG.fullmatch(release["tag_name"])
        if not match or release["draft"]:
            continue
        version = f"{match[1]}-caspar.{match[2]}"
        names = {asset["name"] for asset in release["assets"]}
        if {filename(version), "SHA256SUMS"} <= names:
            releases[version] = release["tag_name"]
    if requested:
        version_key(requested)
    version = requested or max(releases, key=version_key, default=None)
    if version not in releases:
        raise ValueError(f"no matching personal release for {host()}")
    if current and version_key(version) <= version_key(current):
        if requested and version != current:
            raise ValueError("upgrade refuses a downgrade; use rollback")
        return None
    base = f"https://github.com/{REPO}/releases/download/{releases[version]}"
    for name in ("SHA256SUMS", filename(version)):
        fetch(f"{base}/{name}", directory / name)
    return directory / filename(version)


def verify_archive(archive):
    checks = archive.with_name("SHA256SUMS").read_text().splitlines()
    matches = [line.split()[0] for line in checks
               if len(line.split()) == 2 and line.split()[1] == archive.name]
    if len(matches) != 1 or matches[0] != digest(archive):
        raise ValueError(f"checksum mismatch for {archive.name}")


def extract(archive, stage):
    # Extract only ordinary files into a fresh private directory. Never honor
    # archive ownership, links, devices, special permissions or absolute paths.
    total = 0
    with tarfile.open(archive, "r:gz") as package:
        for index, member in enumerate(package):
            path = Path(member.name)
            if index >= 2048 or not path.parts or path.is_absolute() or ".." in path.parts:
                raise ValueError("invalid archive path or member count")
            if not member.isfile() or member.size < 0:
                raise ValueError("expected regular files only")
            total += member.size
            if total > MAX_BYTES:
                raise ValueError("archive exceeds size limit")
            target = stage / path
            target.parent.mkdir(parents=True, exist_ok=True)
            with package.extractfile(member) as source, target.open("xb") as out:
                shutil.copyfileobj(source, out)
            target.chmod(0o755 if member.mode & 0o111 else 0o644)


def metadata(directory):
    info = json.loads((directory / "personal.json").read_text())
    version_key(info["version"])
    if info["target"] != host() or not re.fullmatch("[0-9a-f]{40}", info["commit"]):
        raise ValueError("incompatible target or invalid source commit")
    return info


def verify_install(directory, version):
    info = metadata(directory)
    if info["version"] != version:
        raise ValueError("installed version mismatch")
    files = info["files"]
    for name in ("bin/cosh", "bin/coshctl", "bin/cosh-cli", f"{LIB}/cosh-shell",
                 f"{LIB}/cosh-core", f"{LIB}/cosh-gateway"):
        if name not in files or not os.access(directory / name, os.X_OK):
            raise ValueError(f"missing executable: {name}")
    for name, expected in files.items():
        path = directory / name
        if not path.resolve().is_relative_to(directory.resolve()) or digest(path) != expected:
            raise ValueError(f"invalid installed file: {name}")
    return info


def smoke(directory, version):
    with tempfile.TemporaryDirectory() as scratch:
        env = dict(os.environ, HOME=scratch, COSH_HOME=scratch)
        launcher = str(directory / "bin/cosh")
        for args in (["--version"], ["agent", "list", "--output", "jsonl"]):
            output = subprocess.check_output([launcher, *args], env=env, text=True, timeout=20)
            if args == ["--version"] and output.strip() != f"cosh {version}":
                raise ValueError("unexpected cosh version")
            if args[0] == "agent" and json.loads(output)["event"] != "harnesses":
                raise ValueError("harness registry unavailable")


def configure_resources(directory, final):
    data = final / "share/anolisa"
    (directory / LIB / "resources.conf").write_text(
        f"profile=user\nskill_dir={data}/skills\nextension_dir={data}/extensions\n"
    )


def build_local(source, final, stage, info):
    """Build a reviewed checkout locally. Never launch the prebuilt binaries."""
    source = source.resolve()
    root = source / "src/cosh-ng"
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=source, text=True).strip()
    if commit != info["commit"] or subprocess.check_output(
        ["git", "status", "--porcelain", "--", "."], cwd=root
    ):
        raise ValueError("expected a clean cosh-ng checkout at the release commit")
    target = final / "target"
    if final.is_symlink() or target.is_symlink():
        raise ValueError("unexpected source build link")
    final.mkdir(exist_ok=True)
    if any(entry != target for entry in final.iterdir()):
        raise ValueError(f"unexpected contents in {final}")
    subprocess.run(
        ["cargo", "build", "--release", "--workspace", "--locked", "--target-dir", target],
        cwd=root, check=True,
    )
    # Keep the executables together in Cargo's version-specific build tree.
    # Only the launcher, manager, and static resources come from the archive.
    release = target / "release"
    with tempfile.TemporaryDirectory() as scratch:
        for name in ("cosh-shell", "cosh-core", "cosh-gateway", "cosh-cli"):
            subprocess.run([release / name, "--version"], check=True, timeout=20,
                           env=dict(os.environ, HOME=scratch, COSH_HOME=scratch))
    (final / "bin").mkdir()
    for name in COMMANDS:
        (stage / "bin" / name).rename(final / "bin" / name)
    (final / "bin/cosh-cli").symlink_to("../target/release/cosh-cli")
    (final / LIB).parent.mkdir(parents=True)
    (final / LIB).symlink_to("../../target/release")
    for folder in ("share", ".anolisa"):
        if (stage / folder).is_dir():
            (stage / folder).rename(final / folder)
    configure_resources(final, final)
    info["files"] = {name: digest(final / name) for name in info["files"]}
    info["source_build"] = True
    (final / "personal.json").write_text(json.dumps(info, indent=2) + "\n")


class Installation:
    def __init__(self, prefix):
        self.bin = prefix / "bin"
        self.root = prefix / "opt/cosh-caspar"
        self.versions = self.root / "versions"

    def link_version(self, name):
        link = self.root / name
        if not link.is_symlink():
            if link.exists():
                raise ValueError(f"refusing to replace {link}")
            return None
        value = os.readlink(link)
        version = Path(value).name
        version_key(version)
        if value != f"versions/{version}":
            raise ValueError(f"unexpected link: {link}")
        return version

    def status(self):
        current = self.link_version("current")
        print(f"Current:  {current or 'not installed'}")
        print(f"Previous: {self.link_version('previous') or '-'}")
        print(f"Target:   {host()}")
        if current:
            info = metadata(self.versions / current)
            print(f"Commit:   {info['commit']}")
            print(f"Build:    {'local source' if info.get('source_build') else 'prebuilt'}")
            print(f"Launcher: {self.bin / 'cosh'}")

    def installed(self):
        versions = [p.name for p in self.versions.iterdir()
                    if VERSION.fullmatch(p.name) and not p.is_symlink() and (p / "personal.json").is_file()]
        current = self.link_version("current")
        for version in sorted(versions, key=version_key, reverse=True):
            print("*" if version == current else " ", version)

    def activate(self, version):
        version_key(version)
        directory = self.versions / version
        if directory.is_symlink() or not directory.is_dir():
            raise ValueError(f"version is not installed: {version}")
        verify_install(directory, version)
        smoke(directory, version)
        current = self.link_version("current")
        self.link_version("previous")
        self.bin.mkdir(parents=True, exist_ok=True)
        for name in COMMANDS:
            link = self.bin / name
            expected = self.root / "current/bin" / name
            if os.path.lexists(link) and (not link.is_symlink() or os.readlink(link) != str(expected)):
                raise ValueError(f"refusing to overwrite an unmanaged command: {link}")
        created = []
        try:
            for name in COMMANDS:
                link = self.bin / name
                if not os.path.lexists(link):
                    link.symlink_to(self.root / "current/bin" / name)
                    created.append(link)
            if current != version:
                # Both the CLI and its manager move together via one atomic rename.
                with tempfile.TemporaryDirectory(dir=self.root) as tmp:
                    next_link = Path(tmp) / "current"
                    next_link.symlink_to(f"versions/{version}")
                    if current:
                        previous = Path(tmp) / "previous"
                        previous.symlink_to(f"versions/{current}")
                        previous.replace(self.root / "previous")
                    next_link.replace(self.root / "current")
        except BaseException:
            for link in created:
                link.unlink()
            raise
        self.status()

    def install(self, archive, upgrade, source=None):
        verify_archive(archive)
        with tempfile.TemporaryDirectory(dir=self.root) as tmp:
            stage = Path(tmp)
            extract(archive, stage)
            info = metadata(stage)
            version = info["version"]
            if archive.name != filename(version):
                raise ValueError("archive name does not match release")
            current = self.link_version("current")
            if upgrade and current and version_key(version) < version_key(current):
                raise ValueError("upgrade refuses a downgrade; use rollback")
            final = self.versions / version
            if final.is_symlink():
                raise ValueError(f"unexpected version symlink: {final}")
            if (final / "personal.json").exists():
                existing = metadata(final)
                if existing["commit"] != info["commit"] or existing.get("archive_sha256") != digest(archive):
                    raise ValueError(f"version {version} already exists with different contents")
            else:
                verify_install(stage, version)
                info["archive_sha256"] = digest(archive)
                if source:
                    build_local(source, final, stage, info)
                else:
                    configure_resources(stage, final)
                    (stage / "personal.json").write_text(json.dumps(info, indent=2) + "\n")
                    smoke(stage, version)
                    stage.rename(final)
        self.activate(version)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("install", "upgrade"):
        sub = commands.add_parser(name, help=f"{name} a checked personal release")
        source = sub.add_mutually_exclusive_group()
        source.add_argument("--archive", type=Path, help="local tar.gz with adjacent SHA256SUMS")
        source.add_argument("--version", help="exact version, e.g. 0.31.0-caspar.1")
        sub.add_argument("--source", type=Path, help="build binaries from a matching local ANOLISA checkout")
    rollback = commands.add_parser("rollback", help="activate a verified local version")
    rollback.add_argument("version", nargs="?", help="default: previous version")
    commands.add_parser("list", help="list installed builds")
    commands.add_parser("status", help="show current build and source commit")
    args = parser.parse_args()
    prefix = Path(os.environ.get("COSHCTL_PREFIX", "~/.local")).expanduser()
    if not prefix.is_absolute() or any(c in str(prefix) for c in "\r\n"):
        raise ValueError("expected an absolute user prefix")
    install = Installation(prefix)
    install.versions.mkdir(mode=0o700, parents=True, exist_ok=True)
    if install.root.is_symlink() or install.versions.is_symlink():
        raise ValueError("unexpected installation directory symlink")
    with (install.root / ".lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if args.command == "status":
            install.status()
        elif args.command == "list":
            install.installed()
        elif args.command == "rollback":
            version = args.version or install.link_version("previous")
            if not version:
                raise ValueError("no previous version installed")
            install.activate(version)
        elif args.archive:
            install.install(args.archive, args.command == "upgrade", args.source)
        else:
            with tempfile.TemporaryDirectory(dir=install.root) as tmp:
                upgrade = args.command == "upgrade"
                current = install.link_version("current") if upgrade else None
                archive = download(args.version, Path(tmp), current)
                if archive is None:
                    print(f"Already up to date: {current}")
                    install.activate(current)
                else:
                    install.install(archive, upgrade, args.source)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, subprocess.SubprocessError) as exc:
        sys.exit(f"coshctl: {exc}")
