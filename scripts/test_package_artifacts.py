"""Regression tests for files referenced by packaging manifests."""
from __future__ import annotations

import tempfile
import zipfile
from pathlib import Path
from unittest.mock import patch
import package_artifacts as artifacts
import re
import unittest

from package_artifacts import ROOT, WINDOWS_SCRIPTS


class PackageManifestTests(unittest.TestCase):
    def test_service_and_installers_use_one_registration_name(self):
        service = (ROOT / "crates/host-agent/src/windows/service.rs").read_text(encoding="utf-8")
        name = re.search(r'const SERVICE_NAME: &str = "([^"]+)";', service)
        self.assertIsNotNone(name)
        for relative in ("scripts/install-service.ps1", "scripts/uninstall-service.ps1"):
            with self.subTest(script=relative):
                script = (ROOT / relative).read_text(encoding="utf-8")
                self.assertIn(f"$serviceName = '{name[1]}'", script)
        installer = (ROOT / "packaging/windows/racc-connect.iss").read_text(encoding="utf-8")
        self.assertIn(f"Start-Service -Name {name[1]} ", installer)
        setup = (ROOT / "setup-windows.ps1").read_text(encoding="utf-8")
        self.assertIn(f"Get-Service -Name '{name[1]}'", setup)

    def test_private_acceptance_guides_ship_with_both_packages(self):
        for name in ("PRIVATE_RELEASE", "HARDWARE", "RELEASE_WINDOWS", "RELEASE_MAC"):
            self.assertIn(f"docs/{name}.md", artifacts.DOCS)

    def test_windows_installer_uninstall_helpers_are_in_portable_stage(self):
        installer = (ROOT / "packaging/windows/racc-connect.iss").read_text(encoding="utf-8")
        uninstall_section = installer.split("[UninstallRun]", 1)[1].split("[", 1)[0]
        referenced = {
            f"scripts/{name}"
            for name in re.findall(r'\\scripts\\([^" ]+\.ps1)', uninstall_section)
        }
        self.assertTrue(referenced)
        self.assertTrue(referenced.issubset(set(WINDOWS_SCRIPTS)))

    def test_every_windows_packaging_script_exists(self):
        for relative in WINDOWS_SCRIPTS:
            with self.subTest(script=relative):
                self.assertTrue((ROOT / relative).is_file(), relative)


class PortableTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.dist = self.root / "dist"
        self.binary_dir = self.root / "release"
        self.binary_dir.mkdir()
        # Only headers are needed for the archive platform guards.
        for binary in ("racc-app", "racc-host-agent"):
            (self.binary_dir / binary).write_bytes(b"\xcf\xfa\xed\xfe\x07\0\0\x01")
            (self.binary_dir / (binary + ".exe")).write_bytes(
                b"MZ" + bytes(58) + bytes([64, 0, 0, 0]) + b"PE\0\0\x64\x86")
        for platform in artifacts.PLATFORMS:
            for name, source in artifacts.manifest(platform, self.binary_dir, False).items():
                if source.parent != self.binary_dir:
                    (self.root / name).parent.mkdir(parents=True, exist_ok=True)
                    (self.root / name).write_bytes(b"fixture")
        override = patch.object(artifacts, "ROOT", self.root)
        override.start()
        self.addCleanup(override.stop)

    def build(self, platform="windows-x64", **kwargs):
        return artifacts.package("0.1.0", platform, self.binary_dir, self.dist, **kwargs)

    def test_mac_zip_preserves_executables_and_repeatable_output(self):
        archive, sidecar = self.build("macos-x64")
        first = archive.read_bytes(), sidecar.read_bytes()
        with zipfile.ZipFile(archive) as package:
            for info in package.infolist():
                name = Path(info.filename).name
                executable = name in ("racc-app", "racc-host-agent") or name.endswith(".sh")
                self.assertEqual(info.external_attr >> 16 & 0o777, 0o755 if executable else 0o644)
        self.build("macos-x64")
        self.assertEqual(first, (archive.read_bytes(), sidecar.read_bytes()))

    def test_installer_stage_must_match_exact_release_inputs(self):
        archive, _ = self.build()
        self.build(verify_only=True)
        stage = archive.with_suffix("")
        extra = stage / "untracked.txt"
        extra.write_bytes(b"unexpected")
        with self.assertRaises(ValueError):
            self.build(verify_only=True)
        extra.unlink()
        (stage / "racc-host-agent.exe").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            self.build(verify_only=True)

    def test_preflight_fails_before_replacing_valid_release(self):
        archive, _ = self.build()
        original = archive.read_bytes()
        (self.root / WINDOWS_SCRIPTS[0]).unlink()
        with self.assertRaises(FileNotFoundError):
            self.build()
        self.assertEqual(archive.read_bytes(), original)

    def test_unsupported_and_mismatched_platforms_fail(self):
        with self.assertRaises(ValueError):
            self.build("linux-x64")
        (self.binary_dir / "racc-app").write_bytes(b"wrong-architecture")
        with self.assertRaises(ValueError):
            self.build("macos-x64")
        self.assertFalse(self.dist.exists())


if __name__ == "__main__":
    unittest.main()
