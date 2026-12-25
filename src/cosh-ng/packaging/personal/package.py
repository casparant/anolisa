#!/usr/bin/env python3
"""Assemble a personal build from cosh-ng's native raw staging layout."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

import coshctl


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def build(root, number, output):
    version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    personal = f"{version}-caspar.{number}"
    coshctl.version_key(personal)
    tag = f"cosh-caspar-v{version}-{number}"
    commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    changes = subprocess.check_output(
        ["git", "status", "--porcelain", "--untracked-files=normal", "--", "."], cwd=root
    )
    if changes:
        raise SystemExit("Commit or stash changes in cosh-ng before packaging")
    subprocess.run(["cargo", "build", "--workspace", "--release", "--locked"], cwd=root, check=True)
    output.mkdir(parents=True, exist_ok=True)
    archive = output / coshctl.filename(personal)
    with tempfile.TemporaryDirectory(dir=root / "target") as tmp:
        stage = Path(tmp)
        subprocess.run(
            ["bash", "packaging/raw/package.sh", "stage"], cwd=root, check=True,
            env=dict(os.environ, DESTDIR=str(stage), BIN_DIR=str(root / "target/release")),
        )
        manager = stage / "bin/coshctl"
        shutil.copyfile(HERE / "coshctl.py", manager)
        manager.chmod(0o755)
        launcher = stage / "bin/cosh"
        header, body = launcher.read_text().split("\n", 1)
        # Keep the runtime version and the upstream package contract untouched.
        launcher.write_text(
            header + "\n"
            + 'if [[ $# == 1 && "$1" == --version ]]; then\n'
            + f"    echo 'cosh {personal}'\n    exit 0\nfi\n" + body
        )
        info = {
            "version": personal,
            "target": coshctl.host(),
            "commit": commit,
            "tag": tag,
            "files": {
                p.relative_to(stage).as_posix(): coshctl.digest(p)
                for p in sorted(stage.rglob("*"))
                if p.is_file() and p.name != "resources.conf"
            },
        }
        (stage / "personal.json").write_text(json.dumps(info, indent=2) + "\n")
        with tarfile.open(archive, "w:gz") as package:
            for path in sorted(stage.rglob("*")):
                if path.is_file():
                    member = package.gettarinfo(str(path), path.relative_to(stage).as_posix())
                    member.uid = member.gid = 0
                    member.uname = member.gname = ""
                    with path.open("rb") as contents:
                        package.addfile(member, contents)
        shutil.copyfile(manager, output / "coshctl")
        (output / "coshctl").chmod(0o755)
    with (output / "SHA256SUMS").open("w") as checksums:
        for path in [archive, output / "coshctl"]:
            checksums.write(f"{coshctl.digest(path)}  {path.name}\n")
    print(f"Built {archive} from {commit} for {tag}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("number", type=int, help="personal revision (0 is the local fallback)")
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--source", type=Path, default=ROOT, help="cosh-ng source tree")
    args = parser.parse_args()
    build(args.source.resolve(), args.number, args.output.resolve())
