"""Check project-specific release inputs before handing the package to Builder."""

import hashlib
import json
import re
from pathlib import Path
from zipfile import ZipFile


if __package__:
    from .package import STEM, verify_archive
else:
    from package import STEM, verify_archive


TAG = re.compile(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", re.ASCII)
ARCHIVE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*\.alcomdextension")
CHECKSUMS = "SHA256SUMS.txt"


def version_for(tag):
    if not TAG.fullmatch(tag):
        raise ValueError("Expected a stable version tag in the form vX.Y.Z.")
    return tag[1:]


def manifest_for(tag, data):
    manifest = json.loads(data.decode("utf-8"))
    if not isinstance(manifest, dict) or manifest.get("version") != version_for(tag):
        raise ValueError(f"package.json version must match {tag}.")
    for key in ("id", "displayName"):
        value = manifest.get(key)
        if not isinstance(value, str) or not value.strip():
            raise ValueError(f"package.json must declare {key}.")
    return manifest


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def verify_assets(tag, directory, *, all_targets=False):
    assets = {path.name: path for path in directory.iterdir()}
    archives = [name for name in assets if ARCHIVE.fullmatch(name)]
    if len(archives) != 1:
        raise ValueError("Expected one .alcomdextension archive.")
    archive = archives[0]
    if archive != f"{STEM}-{version_for(tag)}.alcomdextension":
        raise ValueError("The archive filename must include the release version.")
    manifest = archive.removesuffix(".alcomdextension") + ".package.json"
    if set(assets) != {archive, manifest, CHECKSUMS} or not all(
        path.is_file() and not path.is_symlink() for path in assets.values()
    ):
        raise ValueError("Expected the archive, its standalone manifest and SHA256SUMS.txt.")
    digests = {name: sha256(path) for name, path in assets.items()}
    checksums = assets[CHECKSUMS].read_text(encoding="ascii").splitlines()
    if sorted(checksums) != sorted(f"{digests[name]}  {name}" for name in (archive, manifest)):
        raise ValueError("SHA256SUMS.txt must cover the archive and manifest exactly.")
    package_json = assets[manifest].read_bytes()
    identity = manifest_for(tag, package_json)
    with ZipFile(assets[archive]) as package:
        if package.namelist().count("package.json") != 1 or package.read("package.json") != package_json:
            raise ValueError("The archive must contain the same root package.json as the standalone manifest.")
        verify_archive(package, package_json, all_targets)
    return identity["displayName"], assets, digests


if __name__ == "__main__":
    import sys

    directory = Path(sys.argv[1])
    manifest = Path(__file__).resolve().parents[1] / "extension/package.json"
    tag = "v" + json.loads(manifest.read_bytes())["version"]
    verify_assets(tag, directory, all_targets=True)
