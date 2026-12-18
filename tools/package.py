"""Assemble an ALCOMD Discord Presence package from native build outputs."""

import argparse
import hashlib
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import zipfile

PROJECT = Path(__file__).resolve().parents[1]
ROOT = PROJECT / "extension"
MANIFEST = "package.json"
PAGES = "ui/pages.json"
STEM = "alcomd-discord-presence"
TARGETS = {
    "windows-x86_64": f"bin/windows-x86_64/{STEM}.exe",
    "linux-x86_64": f"bin/linux-x86_64/{STEM}",
    "macos-aarch64": f"bin/macos-aarch64/{STEM}",
}
MAX_PROGRAM = 32 * 1024 * 1024


def validate_executable(target, data):
    if not 64 <= len(data) <= MAX_PROGRAM:
        raise ValueError(f"Invalid executable size for {target}")
    if target == "windows-x86_64":
        offset = int.from_bytes(data[60:64], "little")
        valid = data.startswith(b"MZ") and data[offset:offset + 6] == b"PE\0\0\x64\x86"
    elif target == "linux-x86_64":
        valid = data.startswith(b"\x7fELF\x02\x01") and data[18:20] == b"\x3e\x00"
    elif target == "macos-aarch64":
        valid = data.startswith(b"\xcf\xfa\xed\xfe\x0c\x00\x00\x01")
    else:
        valid = False
    if not valid:
        raise ValueError(f"Unexpected executable architecture for {target}")


def manifest_for_targets(targets):
    metadata = json.loads((ROOT / MANIFEST).read_text(encoding="utf-8"))
    if (metadata["id"] != "com.vrclearn.alcomd-discord-presence"
            or metadata["backend"] != {"mode": "on_demand", "targets": TARGETS}
            or metadata["ui"] != {"pages": PAGES}
            or metadata["schema"] != 1 or metadata["api"] != 1
            or set(metadata) != {"schema", "api", "id", "displayName", "description", "localizations",
                                 "version", "author", "license", "ui", "backend"}):
        raise ValueError("Invalid native package manifest")
    if not targets or set(targets) - TARGETS.keys():
        raise ValueError("Supply at least one supported target")
    metadata["backend"]["targets"] = {key: path for key, path in TARGETS.items() if key in targets}
    return (json.dumps(metadata, ensure_ascii=False, indent=4) + "\n").encode("utf-8")


def pages():
    return (ROOT / PAGES).read_text(encoding="utf-8").encode("utf-8")


def write_archive(path, files):
    with zipfile.ZipFile(path, "x", allowZip64=False) as archive:
        for name, data in sorted(files.items()):
            entry = zipfile.ZipInfo(name)
            entry.create_system = 3
            entry.external_attr = (0o100755 if name.startswith("bin/") else 0o100644) << 16
            archive.writestr(entry, data)


def write_release(output, files):
    if output.exists() or output.is_symlink():
        raise ValueError("release directory already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    version = json.loads(files[MANIFEST])["version"]
    if not isinstance(version, str) or not re.fullmatch(r"[0-9][0-9A-Za-z.+-]{0,127}", version):
        raise ValueError("Invalid package version")
    with TemporaryDirectory(prefix=".discord-presence-release-", dir=output.parent) as temporary:
        release = Path(temporary) / "release"
        release.mkdir()
        archive = release / f"{STEM}-{version}.alcomdextension"
        write_archive(archive, files)
        manifest_asset = release / f"{STEM}-{version}.package.json"
        manifest_asset.write_bytes(files[MANIFEST])
        checksums = "".join(
            f"{hashlib.sha256(asset.read_bytes()).hexdigest()}  {asset.name}\n"
            for asset in (archive, manifest_asset)
        )
        (release / "SHA256SUMS.txt").write_bytes(checksums.encode("ascii"))
        release.rename(output)


def build_files(binaries):
    targets = {}
    for arg in binaries:
        target, separator, file = arg.partition("=")
        if not separator or target not in TARGETS or target in targets:
            raise ValueError("Expected one --binary TARGET=PATH per supported target")
        path = Path(file)
        if path.is_symlink() or not path.is_file() or path.stat().st_size > MAX_PROGRAM:
            raise ValueError(f"Invalid executable for {target}")
        data = path.read_bytes()
        validate_executable(target, data)
        targets[target] = data
    return {
        MANIFEST: manifest_for_targets(targets),
        PAGES: pages(),
        **{TARGETS[key]: data for key, data in targets.items()},
    }


def verify_archive(package, manifest, all_targets):
    targets = json.loads(manifest)["backend"]["targets"]
    if not isinstance(targets, dict) or manifest != manifest_for_targets(targets):
        raise ValueError("Manifest differs from the approved target set")
    if all_targets and targets != TARGETS:
        raise ValueError("Publishing requires all supported native targets")
    expected = [MANIFEST, PAGES, *targets.values()]
    if sorted(package.namelist()) != sorted(expected) or package.read(PAGES) != pages():
        raise ValueError("Archive contents do not match the declaration")
    for target, entry in targets.items():
        if package.getinfo(entry).file_size > MAX_PROGRAM:
            raise ValueError(f"Invalid executable size for {target}")
        validate_executable(target, package.read(entry))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", action="append", required=True, metavar="TARGET=PATH")
    output = parser.add_mutually_exclusive_group(required=True)
    output.add_argument("--out", type=Path, help="development archive path")
    output.add_argument("--release-dir", type=Path, help="new directory for the three assets")
    args = parser.parse_args()
    try:
        files = build_files(args.binary)
        if args.out is not None:
            if args.out.suffix != ".alcomdextension":
                parser.error("output must end in .alcomdextension")
            write_archive(args.out, files)
        else:
            write_release(args.release_dir, files)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(args.out or args.release_dir)


if __name__ == "__main__":
    main()
