import hashlib
import io
import json
import tarfile
import tempfile
import unittest
from pathlib import Path

import install_antigravity as agy


def archive(path: Path, files: dict[str, bytes]) -> str:
    with tarfile.open(path, "w:gz") as tar:
        for name, data in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
    return hashlib.sha512(path.read_bytes()).hexdigest()


class InstallAntigravityTests(unittest.TestCase):
    def test_platform_keys_match_the_manifest_names(self):
        self.assertEqual(agy.platform_key("Linux", "x86_64"), "linux_amd64")
        self.assertEqual(agy.platform_key("Linux", "aarch64"), "linux_arm64")
        self.assertEqual(agy.platform_key("Darwin", "arm64"), "darwin_arm64")
        with self.assertRaises(ValueError):
            agy.platform_key("Windows", "AMD64")

    def test_a_pinned_version_needs_no_manifest(self):
        def never(url):
            raise AssertionError(f"fetched {url}")

        release = agy.resolve("1.6.1", "linux_amd64", fetch=never)
        self.assertEqual(release["version"], "1.6.1")
        self.assertIn("/1.6.1-", release["url"])
        self.assertEqual(len(release["sha512"]), 128)
        with self.assertRaises(ValueError):
            agy.resolve("0.0.1", "linux_amd64", fetch=never)
        with self.assertRaises(ValueError):
            agy.resolve("1.6.1", "linux_arm64", fetch=never)

    def test_every_pin_is_a_checked_https_archive(self):
        for version, builds in agy.PINNED.items():
            for key, build in builds.items():
                with self.subTest(version=version, key=key):
                    agy.check_release({"version": version, **build})

    def test_latest_reads_the_platform_manifest(self):
        seen = []

        def fetch(url):
            seen.append(url)
            return json.dumps({"version": "1.7.0", "url": agy.STORAGE + "1.7.0-1/cli.tar.gz", "sha512": "a" * 128})

        release = agy.resolve("latest", "darwin_arm64", fetch=fetch)
        self.assertEqual(release["version"], "1.7.0")
        self.assertTrue(seen[0].endswith("/manifests/darwin_arm64.json"))

    def test_a_manifest_without_a_digest_or_https_is_refused(self):
        good = {"version": "1.7.0", "url": agy.STORAGE + "1.7.0-1/cli.tar.gz", "sha512": "a" * 128}
        for bad in (
            {**good, "sha512": "abc"},
            {**good, "url": "http://example.invalid/cli.tar.gz"},
            {**good, "url": "https://example.invalid/cli.tar.gz"},
            {**good, "url": agy.STORAGE + "../other/cli.tar.gz"},
            {**good, "version": ""},
            {**good, "version": "1.7.0'; echo x"},
        ):
            with self.assertRaises(ValueError):
                agy.parse_manifest(json.dumps(bad))

    def test_only_the_executable_is_unpacked_and_agy_links_to_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            archive(tmp / "cli.tar.gz", {"antigravity": b"#!/bin/sh\n", "../escape": b"no", "extra.txt": b"no"})
            dest = tmp / "bin"
            target = agy.extract_binary(tmp / "cli.tar.gz", dest)
            self.assertEqual(target.read_bytes(), b"#!/bin/sh\n")
            self.assertTrue(target.stat().st_mode & 0o100)
            self.assertEqual((dest / "agy").resolve(), target.resolve())
            self.assertEqual(sorted(p.name for p in dest.iterdir()), ["agy", "antigravity"])
            self.assertFalse((tmp / "escape").exists())

    def test_an_archive_without_the_executable_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            archive(tmp / "cli.tar.gz", {"README": b"x"})
            with self.assertRaises(ValueError):
                agy.extract_binary(tmp / "cli.tar.gz", tmp / "bin")


if __name__ == "__main__":
    unittest.main()
