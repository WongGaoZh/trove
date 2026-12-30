import hashlib
import json
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("prepare_windows_artifact.py")


def write_pe(path, machine=0x8664):
    data = bytearray(128)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<H", data, 68, machine)
    path.write_bytes(data)


class WindowsArtifactTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for directory in ("bundle", "installed", "build", "output"):
            (self.root / directory).mkdir()
        (self.root / "bundle/Trove_0.1.1_x64-setup.exe").write_bytes(b"installer")
        for directory in ("installed", "build"):
            write_pe(self.root / directory / "rust-api-client.exe")
            write_pe(self.root / directory / "trove-mcp.exe")

    def run_script(self):
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(self.root / "bundle"),
             str(self.root / "installed"), str(self.root / "build"),
             str(self.root / "output"), "--version", "0.1.1",
             "--commit", "a" * 40, "--run-url", "https://github.com/example/repo/actions/runs/123"],
            capture_output=True, text=True, check=False,
        )

    def test_candidate_contains_installer_checksum_and_provenance(self):
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        installer = self.root / "output/Trove_0.1.1_x64-setup-unsigned.exe"
        self.assertEqual(installer.read_bytes(), b"installer")
        digest = hashlib.sha256(b"installer").hexdigest()
        self.assertEqual((self.root / "output/SHA256SUMS.txt").read_text(),
                         f"{digest}  {installer.name}\n")
        metadata = json.loads((self.root / "output/build-info.json").read_text())
        self.assertEqual(metadata["version"], "0.1.1")
        self.assertEqual(metadata["commit"], "a" * 40)
        self.assertEqual(metadata["run_url"], "https://github.com/example/repo/actions/runs/123")
        self.assertFalse(metadata["signed"])

    def test_rejects_missing_or_different_installed_mcp(self):
        (self.root / "installed/trove-mcp.exe").write_bytes(b"different")
        self.assertNotEqual(self.run_script().returncode, 0)
        self.assertEqual(list((self.root / "output").iterdir()), [])

    def test_accepts_only_nsis_bundle_marker_change_in_main(self):
        marker = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
        patched = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
        built = self.root / "build/rust-api-client.exe"
        installed = self.root / "installed/rust-api-client.exe"
        built.write_bytes(built.read_bytes() + marker + b"end")
        installed.write_bytes(built.read_bytes().replace(marker, patched, 1))
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_rejects_other_changes_even_with_nsis_marker(self):
        marker = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
        patched = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
        built = self.root / "build/rust-api-client.exe"
        installed = self.root / "installed/rust-api-client.exe"
        built.write_bytes(built.read_bytes() + marker + b"end")
        installed.write_bytes(built.read_bytes().replace(marker, patched, 1) + b"extra")
        self.assertNotEqual(self.run_script().returncode, 0)

    def test_rejects_marker_change_in_mcp(self):
        marker = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
        patched = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
        built = self.root / "build/trove-mcp.exe"
        installed = self.root / "installed/trove-mcp.exe"
        built.write_bytes(built.read_bytes() + marker)
        installed.write_bytes(built.read_bytes().replace(marker, patched, 1))
        self.assertNotEqual(self.run_script().returncode, 0)

    def test_rejects_ambiguous_main_marker(self):
        marker = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
        patched = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
        built = self.root / "build/rust-api-client.exe"
        installed = self.root / "installed/rust-api-client.exe"
        built.write_bytes(built.read_bytes() + marker * 2)
        installed.write_bytes(built.read_bytes().replace(marker, patched, 1))
        self.assertNotEqual(self.run_script().returncode, 0)

    def test_rejects_non_x64_application(self):
        write_pe(self.root / "installed/rust-api-client.exe", machine=0x14C)
        self.assertNotEqual(self.run_script().returncode, 0)

    def test_rejects_ambiguous_installer(self):
        (self.root / "bundle/other.exe").write_bytes(b"other")
        self.assertNotEqual(self.run_script().returncode, 0)


if __name__ == "__main__":
    unittest.main()
