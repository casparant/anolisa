#!/usr/bin/env python3
"""Build user-mode raw artifacts and a versioned ANOLISA distribution index."""

import argparse
import hashlib
import os
import platform
import re
import subprocess
import tarfile
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGETS = [(os_name, arch) for os_name in ("macos", "linux") for arch in ("aarch64", "x86_64")]
PATTERN = re.compile(r"cosh-ng-(\d+\.\d+\.\d+-caspar\.\d+)-(linux|macos)-(aarch64|x86_64)\.tar\.gz")


def sha256(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def pack(stage, destination, version, system, arch):
    manifest = stage / ".anolisa/component.toml"
    text = manifest.read_text()
    upstream = tomllib.loads(text)["component"]["version"]
    if not version.startswith(upstream + "-caspar."):
        raise ValueError("workspace and personal version mismatch")
    text = text.replace(f'version = "{upstream}"', f'version = "{version}"', 1)
    text = text.replace('modes = ["user", "system"]', 'modes = ["user"]')
    text = text.replace('modes = ["system", "user"]', 'modes = ["user"]')
    if system == "macos":
        # Allow the OS to finish its first-launch assessment after replacement.
        text = text.replace("timeout_secs = 5\n", "timeout_secs = 30\n")
    if tomllib.loads(text)["component"]["layout"]["modes"] != ["user"]:
        raise ValueError("personal builds must use the user layout")
    manifest.write_text(text)
    launcher = stage / "bin/cosh"
    header, body = launcher.read_text().split("\n", 1)
    launcher.write_text(header + '\nif [[ $# == 1 && "$1" == --version ]]; then\n'
                        + f"    echo 'cosh {version}'\n    exit 0\nfi\n" + body)
    destination.mkdir(parents=True, exist_ok=True)
    archive = destination / f"cosh-ng-{version}-{system}-{arch}.tar.gz"
    with tarfile.open(archive, "w:gz") as output:
        for file in sorted(stage.rglob("*")):
            if file.is_file():
                member = output.gettarinfo(str(file), file.relative_to(stage).as_posix())
                member.uid = member.gid = 0
                member.uname = member.gname = ""
                with file.open("rb") as contents:
                    output.addfile(member, contents)
    print(archive)


def build(revision, destination):
    if revision < 1:
        raise ValueError("expected a positive personal revision")
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    system = {"Darwin": "macos", "Linux": "linux"}[platform.system()]
    arch = {"arm64": "aarch64", "aarch64": "aarch64", "x86_64": "x86_64"}[platform.machine()]
    subprocess.run(["cargo", "build", "--release", "--workspace", "--locked"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        subprocess.run(["bash", "packaging/raw/package.sh", "stage"], cwd=ROOT,
                       env=dict(os.environ, DESTDIR=tmp, BIN_DIR=str(ROOT / "target/release")),
                       check=True)
        pack(Path(tmp), destination, f"{version}-caspar.{revision}", system, arch)


def index(directory, root, release):
    root.mkdir(parents=True, exist_ok=True)
    target_list = ", ".join(f'{{ os = "{os_name}", arch = "{arch}" }}' for os_name, arch in TARGETS)
    (root / "components-v2.toml").write_text(
        'schema_version = 2\n\n[[components]]\nname = "cosh-ng"\n'
        + f"targets = [{target_list}]\n"
    )
    path = root / "index-v2.toml"
    text = path.read_text() if path.exists() else 'schema_version = 1\npublisher = "casparant"\n'
    seen = {(row["version"], row["os"], row["arch"]) for row in tomllib.loads(text).get("entries", [])}
    for archive in sorted(directory.glob("cosh-ng-*.tar.gz")):
        match = PATTERN.fullmatch(archive.name)
        if not match:
            raise ValueError(f"unexpected archive {archive}")
        version, system, arch = match.groups()
        if (version, system, arch) in seen:
            raise ValueError(f"duplicate version or target: {archive}")
        with tarfile.open(archive) as package:
            manifest = tomllib.loads(package.extractfile(".anolisa/component.toml").read().decode())
        component = manifest["component"]
        if (component["version"] != version or component["name"] != "cosh-ng"
                or system not in component["platform"]["os"] or arch not in component["platform"]["arch"]):
            raise ValueError("artifact name does not match the embedded manifest")
        url = f"https://github.com/casparant/anolisa/releases/download/{release}/{archive.name}" if release else archive.resolve().as_uri()
        text += f'''
[[entries]]
component = "cosh-ng"
version = "{version}"
channel = "stable"
backend = "raw"
artifact_type = "tar_gz"
url = "{url}"
os = "{system}"
arch = "{arch}"
install_modes = ["user"]
sha256 = "{sha256(archive)}"
'''
    tomllib.loads(text)
    path.write_text(text)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--revision", type=int)
    action.add_argument("--index", type=Path)
    parser.add_argument("--release")
    args = parser.parse_args()
    if args.index:
        index(args.output, args.index, args.release)
    else:
        build(args.revision, args.output)
