"""Check ALCOMD release artifacts and publish only from a GitHub Actions tag push."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from zipfile import BadZipFile, ZipFile


TAG = re.compile(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", re.ASCII)
ARCHIVE = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*\.alcomdextension")
CHECKSUMS = "SHA256SUMS.txt"
ACTIONS_BOT = "github-actions[bot]"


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


def verify_assets(tag, directory):
    assets = {path.name: path for path in directory.iterdir()}
    archives = [name for name in assets if ARCHIVE.fullmatch(name)]
    if len(archives) != 1:
        raise ValueError("Expected one .alcomdextension archive.")
    archive = archives[0]
    if not archive.endswith(f"-{version_for(tag)}.alcomdextension"):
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
        if package.testzip() is not None:
            raise ValueError("The archive contains a corrupt entry.")
    return identity["displayName"], assets, digests


def gh(*args):
    return subprocess.check_output(["gh", *args], encoding="utf-8")


def api(endpoint, *args):
    return json.loads(gh("api", endpoint, *args))


def release_for(repo, tag):
    pages = api(f"repos/{repo}/releases?per_page=100", "--paginate", "--slurp")
    matches = [release for page in pages for release in page if release["tag_name"] == tag]
    if len(matches) > 1:
        raise ValueError(f"More than one GitHub Release uses {tag}.")
    return matches[0] if matches else None


def require_tag_revision(repo, tag, revision):
    target = api(f"repos/{repo}/git/ref/tags/{tag}")["object"]
    reference = target["sha"]
    if target["type"] == "tag":
        target = api(f"repos/{repo}/git/tags/{reference}")["object"]
    if target["type"] != "commit" or revision not in (reference, target["sha"]):
        raise ValueError(f"The remote tag {tag} does not point to this workflow commit.")
    return target["sha"]


def missing_assets(release, assets, digests):
    missing = set(assets)
    for asset in release["assets"]:
        name = asset["name"]
        if (
            name not in missing
            or asset["state"] != "uploaded"
            or asset["digest"] != f"sha256:{digests[name]}"
            or asset["size"] != assets[name].stat().st_size
        ):
            raise ValueError(f"Existing GitHub Release asset differs from the build: {name}")
        missing.remove(name)
    return [str(assets[name]) for name in sorted(missing)]


def publish(tag, directory, revision):
    if (
        os.environ.get("GITHUB_EVENT_NAME") != "push"
        or os.environ.get("GITHUB_REF") != f"refs/tags/{tag}"
        or os.environ.get("GITHUB_SHA") != revision
        or not re.fullmatch(r"[0-9a-f]{40}", revision)
    ):
        raise ValueError("Publishing requires the matching GitHub Actions tag-push event.")
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo):
        raise ValueError("GITHUB_REPOSITORY must identify the release repository.")
    name, assets, digests = verify_assets(tag, directory)
    commit = require_tag_revision(repo, tag, revision)
    branch = api(f"repos/{repo}")["default_branch"]
    release = release_for(repo, tag)
    if release is None:
        gh("release", "create", tag, "--repo", repo, "--verify-tag", "--target", commit,
           "--draft", "--generate-notes", "--title", f"{name} {tag}",
           *map(str, sorted(assets.values())))
        release = release_for(repo, tag)
        if release is None:
            raise ValueError("The draft release was not visible after creation.")

    if release["prerelease"]:
        raise ValueError("The version tag already belongs to a prerelease.")
    missing = missing_assets(release, assets, digests)
    if release["draft"]:
        if release["author"]["login"] != ACTIONS_BOT:
            raise ValueError("The tag already has a manually created draft release.")
        if missing:
            gh("release", "upload", tag, "--repo", repo, *missing)
        endpoint = f"repos/{repo}/releases/{release['id']}"
        release = api(endpoint)
        if not release["draft"] or release["tag_name"] != tag or missing_assets(release, assets, digests):
            raise ValueError("The verified draft changed before publication.")
        require_tag_revision(repo, tag, revision)
        release = api(endpoint, "--method", "PATCH", "-F", "draft=false")
    if release["draft"] or release["tag_name"] != tag or missing_assets(release, assets, digests):
        raise ValueError("The public Release is incomplete.")

    print(release["html_url"], flush=True)
    # A release created by the workflow token does not start a separate release-event workflow.
    gh("workflow", "run", "publish-listing.yml", "--repo", repo, "--ref", branch)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    check = commands.add_parser("check-version")
    check.add_argument("--tag", required=True)
    check.add_argument("--manifest", type=Path, default=Path("package.json"))
    for name in ("verify", "publish"):
        action = commands.add_parser(name)
        action.add_argument("--tag", required=True)
        action.add_argument("--assets", required=True, type=Path)
        if name == "publish":
            action.add_argument("--revision", required=True)
    args = parser.parse_args()
    try:
        version_for(args.tag)
        if args.command == "check-version":
            manifest_for(args.tag, args.manifest.read_bytes())
        elif args.command == "verify":
            _, _, digests = verify_assets(args.tag, args.assets.resolve())
            for name, digest in sorted(digests.items()):
                print(f"{digest}  {name}")
        else:
            publish(args.tag, args.assets.resolve(), args.revision)
    except (BadZipFile, KeyError, OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Release check failed: {error}\n")


if __name__ == "__main__":
    main()
