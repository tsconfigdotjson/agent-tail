#!/usr/bin/env python3
"""Install Antigravity CLI (`agy`, binary `antigravity`) for a harness-ci lane.

Antigravity CLI is not on npm. Its updater publishes one manifest per platform:

    https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/<platform>.json

with the current `version`, the archive `url` and its `sha512`. The manifest only names the
current release, and an archive URL carries a build number that cannot be derived from the
version, so each pinned release is recorded here with its URL and digest per platform.

`--version latest` reads the manifest; `--version 1.6.1` uses the pin. Either way the archive
is checked against its SHA-512 before anything is unpacked, and only the `antigravity`
executable is taken from it. `agy` is installed beside it as a link, the name the driver runs.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

MANIFEST = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{platform}.json"
STORAGE = "https://storage.googleapis.com/antigravity-public/antigravity-cli/"

PINNED = {
    "1.6.1": {
        "linux_amd64": {
            "url": STORAGE + "1.6.1-5833254750781440/linux-x64/cli_linux_x64.tar.gz",
            "sha512": "30b9f46b8d3574f6b264ea4599d98ef026e32b46e0bcb1605221d8e2796968ad"
            "f7ab5e5fafefde73719bca5fc3cc481fdc2716061d0463c76961533e3ebcf2c0",
        },
        "darwin_arm64": {
            "url": STORAGE + "1.6.1-5833254750781440/darwin-arm/cli_mac_arm64.tar.gz",
            "sha512": "d520f3b82986213f36b05220ce6fd4b249b4d41a5ac6b18de3db81631d79bbb6"
            "cf996550ebe74e7c46c638e11e9e01a3af05a9d95c375df4be956aac4c961e78",
        },
    },
}


def platform_key(system: str | None = None, machine: str | None = None) -> str:
    """The manifest name for this machine, e.g. `linux_amd64` or `darwin_arm64`."""
    system = (system or platform.system()).lower()
    machine = (machine or platform.machine()).lower()
    arch = {"x86_64": "amd64", "amd64": "amd64", "aarch64": "arm64", "arm64": "arm64"}.get(machine)
    if system not in ("linux", "darwin") or arch is None:
        raise ValueError(f"no Antigravity CLI build for {system}/{machine}")
    return f"{system}_{arch}"


def parse_manifest(text: str) -> dict[str, str]:
    """Check a manifest has the three fields, a https storage URL and a SHA-512."""
    manifest = json.loads(text)
    release = {key: str(manifest.get(key, "")).strip() for key in ("version", "url", "sha512")}
    check_release(release)
    return release


def check_release(release: dict[str, str]) -> None:
    if not re.fullmatch(r"[0-9]+(\.[0-9]+){1,3}(-[0-9A-Za-z.]+)?", release["version"]):
        raise ValueError(f"not a version: {release['version']!r}")
    if not release["url"].startswith(STORAGE) or ".." in release["url"]:
        raise ValueError(f"archive URL is not under {STORAGE}: {release['url']}")
    digest = release["sha512"].lower()
    if len(digest) != 128 or any(ch not in "0123456789abcdef" for ch in digest):
        raise ValueError("sha512 is not 128 hex digits")


def resolve(version: str, key: str, fetch=None) -> dict[str, str]:
    """The release to install: a pin, or the manifest's current one for `latest`."""
    if version != "latest":
        pins = PINNED.get(version)
        if pins is None:
            raise ValueError(f"Antigravity CLI {version} is not pinned; known: {', '.join(sorted(PINNED))}")
        if key not in pins:
            raise ValueError(f"Antigravity CLI {version} has no pinned build for {key}")
        release = {"version": version, **pins[key]}
        check_release(release)
        return release
    fetch = fetch or download_text
    return parse_manifest(fetch(MANIFEST.format(platform=key)))


def download_text(url: str) -> str:
    with urllib.request.urlopen(url, timeout=60) as response:  # noqa: S310 (https, fixed host)
        return response.read().decode("utf-8")


def download(url: str, dest: Path) -> str:
    """Stream `url` to `dest`; return its SHA-512."""
    digest = hashlib.sha512()
    with urllib.request.urlopen(url, timeout=300) as response, dest.open("wb") as out:  # noqa: S310
        while chunk := response.read(1 << 20):
            digest.update(chunk)
            out.write(chunk)
    return digest.hexdigest()


def extract_binary(archive: Path, dest: Path) -> Path:
    """Take the regular file named `antigravity` out of the archive, and nothing else."""
    dest.mkdir(parents=True, exist_ok=True)
    target = dest / "antigravity"
    with tarfile.open(archive, "r:gz") as tar:
        member = next(
            (m for m in tar if m.isfile() and Path(m.name).name == "antigravity"),
            None,
        )
        if member is None:
            raise ValueError("archive has no antigravity executable")
        source = tar.extractfile(member)
        assert source is not None
        with source, target.open("wb") as out:
            while chunk := source.read(1 << 20):
                out.write(chunk)
    target.chmod(0o755)
    link = dest / "agy"
    if link.is_symlink() or link.exists():
        link.unlink()
    link.symlink_to("antigravity")
    return target


def install(version: str, dest: Path, key: str | None = None) -> dict[str, str]:
    key = key or platform_key()
    release = resolve(version, key)
    with tempfile.TemporaryDirectory() as tmp:
        archive = Path(tmp) / "antigravity-cli.tar.gz"
        actual = download(release["url"], archive)
        if actual != release["sha512"].lower():
            raise ValueError(f"sha512 mismatch for {release['url']}: got {actual}")
        extract_binary(archive, dest)
    return release


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", required=True, help="`latest` or a pinned version")
    parser.add_argument("--dest", type=Path, help="directory to install `antigravity` and `agy` into")
    parser.add_argument("--print-latest", action="store_true", help="print the manifest's current version and exit")
    args = parser.parse_args(argv)
    try:
        if args.print_latest:
            print(resolve("latest", platform_key())["version"])
            return 0
        if args.dest is None:
            parser.error("--dest is required to install")
        release = install(args.version, args.dest)
    except (ValueError, OSError, json.JSONDecodeError) as error:
        print(f"install_antigravity: {error}", file=sys.stderr)
        return 1
    print(release["version"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
