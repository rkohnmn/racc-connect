#!/usr/bin/env python3
"""Create a deterministic, explicitly enumerated private portable release."""
from __future__ import annotations

import argparse
import shutil
import tempfile
import zipfile
from pathlib import Path

try:
    from .write_sha256 import sha256_file, write_sidecars
except ImportError:
    from write_sha256 import sha256_file, write_sidecars

ROOT = Path(__file__).resolve().parents[1]
DOCS = ["README.md", "CHANGELOG.md", "THIRD_PARTY_LICENSES.md", "docs/USER_GUIDE.md",
        "docs/PACKAGING.md", "docs/PRIVATE_RELEASE.md", "docs/HARDWARE.md",
        "docs/RELEASE_WINDOWS.md", "docs/RELEASE_MAC.md", "docs/ASSETS.md", "docs/LICENSE_OPTIONS.md", "docs/ui-session-demo.png"]
WINDOWS_SCRIPTS = ["scripts/install-service.ps1", "scripts/uninstall-service.ps1",
                   "scripts/firewall-rules.ps1", "scripts/firewall-rules-remove.ps1",
                   "scripts/set-app-autostart.ps1", "scripts/remove-app-autostart.ps1"]
MAC_SCRIPTS = ["scripts/install-launch-agents.sh", "scripts/uninstall-launch-agents.sh"]
MAC_SUPPORT_FILES = ["packaging/macos/com.racc.connect.host-agent.plist.in"]
PLATFORMS = ("windows-x64", "macos-x64")


def validate_executable(path: Path, platform: str) -> None:
    """Reject stale cross-builds before attaching an x64 platform label."""
    with path.open("rb") as binary:
        header = binary.read(64)
        if platform == "windows-x64":
            binary.seek(int.from_bytes(header[60:64], "little"))
            if header.startswith(b"MZ") and binary.read(6) == b"PE\0\0\x64\x86":
                return
        elif header.startswith(b"\xcf\xfa\xed\xfe\x07\0\0\x01"):
            return
    raise ValueError(f"expected a {platform} executable: {path}")


def manifest(platform: str, binary_dir: Path, dry_run: bool) -> dict[str, Path]:
    if platform not in PLATFORMS:
        raise ValueError("unsupported release platform")
    windows = platform == "windows-x64"
    files = {}
    for name in ("racc-app", "racc-host-agent"):
        filename = name + (".exe" if windows else "")
        binary = binary_dir / filename
        if dry_run:
            print(f"Would include binary: {binary}")
        else:
            validate_executable(binary, platform)
        files[filename] = binary
    icons = ["racc-connect.ico", "racc-tray-connected.png", "racc-tray-disconnected.png"] if windows else [
        "racc-connect.icns", "racc-menubar-template.png"]
    support = WINDOWS_SCRIPTS if windows else MAC_SCRIPTS + MAC_SUPPORT_FILES
    for relative in DOCS + support + [f"assets/icons/{name}" for name in icons]:
        source = ROOT / relative
        if not source.is_file() or source.resolve() != source or source.stat().st_size == 0:
            raise FileNotFoundError(f"missing, linked or empty package input: {relative}")
        files[relative] = source
    return files


def verify_stage(stage: Path, files: dict[str, Path]) -> None:
    """Reject extra files and reparse points before the installer reads the stage."""
    if not stage.is_dir() or stage.resolve() != stage:
        raise ValueError(f"invalid portable stage: {stage}")
    found = set()
    for item in stage.rglob("*"):
        if item.is_symlink() or item.resolve() != item:
            raise ValueError(f"linked stage entry: {item}")
        if not item.is_dir():
            name = item.relative_to(stage).as_posix()
            if name not in files or not item.is_file() or sha256_file(item) != sha256_file(files[name]):
                raise ValueError(f"unexpected or changed stage entry: {name}")
            found.add(name)
    if files.keys() != found:
        raise ValueError(f"missing stage entries: {sorted(files.keys() - found)}")


def package(version: str, platform: str, binary_dir: Path, output: Path, dry_run: bool = False,
            verify_only: bool = False) -> tuple[Path, Path]:
    if not version or any(ch not in "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz.+-" for ch in version):
        raise ValueError("version contains unsafe path characters")
    if output.resolve() != ROOT / "dist":
        raise ValueError("output must remain in the repository dist directory")
    files = manifest(platform, binary_dir, dry_run)
    package_name = f"racc-connect-{version}-{platform}"
    output = output.resolve()
    stage = output / package_name
    if stage.resolve() != stage or stage.is_symlink():
        raise ValueError("linked staging directory")
    archive = output / f"{package_name}.zip"
    checksum = archive.with_name(archive.name + ".sha256")
    if dry_run:
        print(f"Would stage {len(files)} files in {stage}, create {archive} and {checksum.name}")
        return archive, checksum
    if verify_only:
        verify_stage(stage, files)
        return archive, checksum

    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as temp:
        pending = Path(temp) / package_name
        temp_archive = Path(temp) / archive.name
        with zipfile.ZipFile(temp_archive, "w") as zipped:
            for name, source in sorted(files.items()):
                destination = pending / name
                destination.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(source, destination)
                executable = name in ("racc-app", "racc-host-agent") or name.endswith(".sh")
                mode = 0o755 if executable else 0o644
                destination.chmod(mode)
                info = zipfile.ZipInfo(f"{package_name}/{name}", date_time=(1980, 1, 1, 0, 0, 0))
                info.create_system = 3  # Unix permissions survive extraction on macOS.
                info.external_attr = (0o100000 | mode) << 16
                zipped.writestr(info, destination.read_bytes(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
        verify_stage(pending, files)
        write_sidecars([temp_archive])
        if stage.exists():
            stage.rename(Path(temp) / "previous")
        pending.rename(stage)
        temp_archive.replace(archive)
        (Path(temp) / checksum.name).replace(checksum)
    print(f"Portable package: {archive} ({archive.stat().st_size} bytes)")
    return archive, checksum


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--version", required=True)
    parser.add_argument("--platform", required=True, choices=PLATFORMS)
    parser.add_argument("--binary-dir", type=Path, default=ROOT / "target" / "release")
    parser.add_argument("--output", type=Path, default=ROOT / "dist")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true")
    mode.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    package(args.version, args.platform, args.binary_dir, args.output, args.dry_run, args.verify_only)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
