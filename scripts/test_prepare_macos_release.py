"""Exercise release staging without creating a real GitHub Release."""
import hashlib
import tempfile
import unittest
from pathlib import Path

from prepare_macos_release import prepare


class PrepareReleaseTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / "download"
        self.dest = self.root / "release"
        self.version = "0.1.1"
        for arch, suffix in (("arm64", "aarch64"), ("x86_64", "x64")):
            folder = self.source / f"Trove-{self.version}-macOS-{arch}"
            folder.mkdir(parents=True)
            dmg = folder / f"Trove_{self.version}_{suffix}.dmg"
            content = f"synthetic {arch}".encode()
            dmg.write_bytes(content)
            digest = hashlib.sha256(content).hexdigest()
            (folder / "SHA256SUMS.txt").write_text(f"{digest}  ./{dmg.name}\n")

    def test_both_architectures(self):
        prepare(self.source, self.dest, self.version)
        self.assertEqual(
            {p.name for p in self.dest.iterdir()},
            {"Trove_0.1.1_aarch64.dmg", "Trove_0.1.1_x64.dmg", "SHA256SUMS.txt"},
        )
        manifest = (self.dest / "SHA256SUMS.txt").read_text().splitlines()
        self.assertEqual(len(manifest), 2)
        for line in manifest:
            digest, name = line.split("  ", 1)
            self.assertEqual(digest, hashlib.sha256((self.dest / name).read_bytes()).hexdigest())

    def test_missing_intel_rejected_without_staging(self):
        (self.source / "Trove-0.1.1-macOS-x86_64" / "Trove_0.1.1_x64.dmg").unlink()
        with self.assertRaises(ValueError):
            prepare(self.source, self.dest, self.version)
        self.assertFalse(self.dest.exists())

    def test_tampered_asset_rejected_without_staging(self):
        (self.source / "Trove-0.1.1-macOS-arm64" / "Trove_0.1.1_aarch64.dmg").write_bytes(b"tampered")
        with self.assertRaises(ValueError):
            prepare(self.source, self.dest, self.version)
        self.assertFalse(self.dest.exists())

    def test_mismatched_version_rejected(self):
        with self.assertRaises(ValueError):
            prepare(self.source, self.dest, "0.1.2")
        self.assertFalse(self.dest.exists())
