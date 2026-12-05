"""Assemble the Discord Presence extension archive."""

import argparse
import hashlib
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import zipfile

MANIFEST = "package.json"


def write_archive(path: Path, manifest: bytes, component: bytes) -> None:
    entries = {
        MANIFEST: manifest,
        "component/extension.wasm": component,
    }
    with zipfile.ZipFile(path, "x", compression=zipfile.ZIP_STORED, allowZip64=False) as archive:
        for name, data in sorted(entries.items()):
            archive.writestr(zipfile.ZipInfo(name), data)


def write_release(output: Path, version: str, manifest: bytes, component: bytes) -> None:
    if output.exists() or output.is_symlink():
        raise ValueError("release directory already exists")
    output.parent.mkdir(parents=True, exist_ok=True)
    stem = f"alcomd-discord-presence-{version}"
    with TemporaryDirectory(prefix=".discord-presence-release-", dir=output.parent) as temporary:
        release = Path(temporary) / "release"
        release.mkdir()
        archive = release / f"{stem}.alcomdextension"
        write_archive(archive, manifest, component)
        manifest_asset = release / f"{stem}.package.json"
        manifest_asset.write_bytes(manifest)
        checksums = "".join(
            f"{hashlib.sha256(asset.read_bytes()).hexdigest()}  {asset.name}\n"
            for asset in (archive, manifest_asset)
        )
        (release / "SHA256SUMS.txt").write_bytes(checksums.encode("ascii"))
        release.rename(output)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--component", required=True, type=Path)
    output = parser.add_mutually_exclusive_group(required=True)
    output.add_argument("--out", type=Path, help="development archive path")
    output.add_argument("--release-dir", type=Path, help="new directory for the three GitHub Release assets")
    args = parser.parse_args()
    if args.out is not None and args.out.suffix != ".alcomdextension":
        parser.error("output must end in .alcomdextension")

    manifest = (Path(__file__).resolve().parents[1] / MANIFEST).read_bytes()
    metadata = json.loads(manifest.decode("utf-8"))
    if not isinstance(metadata, dict):
        parser.error("package.json must be a JSON object")
    component = args.component.read_bytes()
    if not component.startswith(b"\x00asm\x0d\x00\x01\x00") or len(component) > 32 * 1024 * 1024:
        parser.error("a bounded WebAssembly component is required")
    if args.out is not None:
        write_archive(args.out, manifest, component)
        print(args.out)
    else:
        version = metadata.get("version")
        if not isinstance(version, str) or not re.fullmatch(r"[0-9][0-9A-Za-z.+-]{0,127}", version):
            parser.error("package.json must declare a version suitable for release filenames")
        try:
            write_release(args.release_dir, version, manifest, component)
        except (OSError, ValueError) as error:
            parser.error(str(error))
        print(args.release_dir)


if __name__ == "__main__":
    main()
