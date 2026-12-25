"""Run offline in a private prefix. Fixtures never start a real Agent."""

import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

import coshctl


class PersonalReleaseTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.prefix = self.root / "install"
        self.manager = coshctl.Installation(self.prefix)
        self.first = self.package(1)
        self.second = self.package(2)

    def package(self, revision, *, broken=False, link=False):
        version = f"0.31.0-caspar.{revision}"
        output = self.root / version
        output.mkdir()
        archive = output / coshctl.filename(version)
        launcher = f"""#!/bin/sh
if [ "$1" = --version ]; then echo 'cosh {version}'; exit; fi
echo '{{"event":"harnesses"}}'
"""
        files = {
            "bin/cosh": b"#!/bin/sh\nexit 2\n" if broken else launcher.encode(),
            "bin/coshctl": Path(coshctl.__file__).read_bytes(),
            "bin/cosh-cli": b"fixture",
            **{f"{coshctl.LIB}/cosh-{name}": b"fixture" for name in ("shell", "core", "gateway")},
        }
        import hashlib
        manifest = {
            "version": version, "commit": "a" * 40, "target": coshctl.host(),
            "files": {name: hashlib.sha256(value).hexdigest() for name, value in files.items()},
        }
        files["personal.json"] = json.dumps(manifest).encode()
        with tarfile.open(archive, "w:gz") as package:
            for name, data in files.items():
                member = tarfile.TarInfo(name)
                member.mode = 0o755
                member.size = len(data)
                package.addfile(member, io.BytesIO(data))
            if link:
                member = tarfile.TarInfo("unsafe")
                member.type = tarfile.SYMTYPE
                member.linkname = "../../outside"
                package.addfile(member)
        (output / "SHA256SUMS").write_text(f"{coshctl.digest(archive)}  {archive.name}\n")
        return archive

    def invoke(self, *args, success=True):
        manager = self.prefix / "bin/coshctl"
        if not manager.exists():
            manager = Path(coshctl.__file__)
        result = subprocess.run(
            [sys.executable, manager, *args], text=True, capture_output=True,
            env=dict(os.environ, COSHCTL_PREFIX=str(self.prefix)),
        )
        self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
        return result

    def test_install_upgrade_and_offline_rollback(self):
        self.invoke("install", "--archive", self.first)
        self.invoke("rollback", success=False)
        self.invoke("upgrade", "--archive", self.second)
        self.invoke("upgrade", "--archive", self.second)
        self.assertIn("* 0.31.0-caspar.2", self.invoke("list").stdout)
        self.invoke("upgrade", "--archive", self.first, success=False)
        self.invoke("rollback")
        self.assertEqual(self.manager.link_version("current"), "0.31.0-caspar.1")
        self.invoke("rollback", "0.31.0-caspar.2")
        self.assertIn("0.31.0-caspar.2", self.invoke("status").stdout)

    def test_bad_updates_leave_active_build_unchanged(self):
        self.invoke("install", "--archive", self.first)
        self.second.write_bytes(b"corrupt")
        for archive in (self.second, self.package(3, broken=True), self.package(4, link=True)):
            self.invoke("upgrade", "--archive", archive, success=False)
            self.assertEqual(self.manager.link_version("current"), "0.31.0-caspar.1")
            self.assertIsNone(self.manager.link_version("previous"))

    def test_unmanaged_commands_are_untouched(self):
        self.manager.bin.mkdir(parents=True)
        original = self.manager.bin / "cosh"
        original.write_text("unrelated installation")
        self.invoke("install", "--archive", self.first, success=False)
        self.assertEqual(original.read_text(), "unrelated installation")
        self.assertIsNone(self.manager.link_version("current"))

    def test_modified_rollback_target_is_rejected(self):
        self.invoke("install", "--archive", self.first)
        self.invoke("upgrade", "--archive", self.second)
        (self.manager.versions / "0.31.0-caspar.1/bin/cosh").write_text("changed")
        self.invoke("rollback", success=False)
        self.assertEqual(self.manager.link_version("current"), "0.31.0-caspar.2")

    def test_remote_selection_filters_drafts_and_sorts_numerically(self):
        releases = []
        for number in (2, 10, 12):
            releases.append({
                "tag_name": f"cosh-caspar-v0.31.0-{number}", "draft": number == 12,
                "assets": [{"name": coshctl.filename(f"0.31.0-caspar.{number}")},
                           {"name": "SHA256SUMS"}],
            })
        releases.append({"tag_name": "cosh-ng/v99.0.0", "draft": False})
        def fake_fetch(url, path):
            if path.name == "releases.json":
                path.write_text(json.dumps(releases))
        with mock.patch.object(coshctl, "fetch", side_effect=fake_fetch):
            archive = coshctl.download(None, self.root)
            self.assertEqual(archive.name, coshctl.filename("0.31.0-caspar.10"))


if __name__ == "__main__":
    unittest.main()
