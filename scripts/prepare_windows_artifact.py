"""Verify an installed NSIS candidate and prepare its checksums and provenance."""
import argparse
import hashlib
import json
import re
import shutil
import struct
from pathlib import Path


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def matches_nsis_main(installed, built):
    # Tauri changes this marker when bundling the main executable for NSIS.
    # Require exactly one source marker and compare every resulting byte.
    original = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
    nsis = b"__TAURI_BUNDLE_TYPE_VAR_NSS"
    source = built.read_bytes()
    return source.count(original) == 1 and installed.read_bytes() == source.replace(original, nsis, 1)


def require_x64(path):
    try:
        with path.open("rb") as source:
            header = source.read(64)
            if len(header) != 64 or header[:2] != b"MZ":
                raise ValueError(f"Not a PE executable: {path}")
            offset = struct.unpack_from("<I", header, 0x3C)[0]
            source.seek(offset)
            signature = source.read(6)
            if len(signature) != 6 or signature[:4] != b"PE\0\0":
                raise ValueError(f"Invalid PE header: {path}")
            if struct.unpack_from("<H", signature, 4)[0] != 0x8664:
                raise ValueError(f"Expected x64 executable: {path}")
    except OSError as error:
        raise ValueError(f"Cannot read executable {path}: {error}") from error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("bundle", "installed", "build", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--run-url", required=True)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.version):
        parser.error("version must be X.Y.Z")
    if not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        parser.error("commit must be a full Git SHA")
    if not args.run_url.startswith("https://github.com/"):
        parser.error("run URL must be a GitHub Actions URL")
    try:
        installers = list(args.bundle.glob("*.exe"))
        if len(installers) != 1:
            raise ValueError(f"Expected one NSIS installer, found {len(installers)}")
        for name in ("rust-api-client.exe", "trove-mcp.exe"):
            installed = args.installed / name
            built = args.build / name
            require_x64(installed)
            require_x64(built)
            if sha256(installed) != sha256(built):
                if name != "rust-api-client.exe" or not matches_nsis_main(installed, built):
                    raise ValueError(f"Installed executable differs from build: {name}")
        installer = installers[0]
        checksum = sha256(installer)
        args.output.mkdir(parents=True, exist_ok=True)
        installer_name = f"{installer.stem}-unsigned.exe"
        shutil.copy2(installer, args.output / installer_name)
        (args.output / "SHA256SUMS.txt").write_text(
            f"{checksum}  {installer_name}\n", encoding="utf-8", newline="\n"
        )
        (args.output / "build-info.json").write_text(
            json.dumps({
                "version": args.version,
                "commit": args.commit,
                "run_url": args.run_url,
                "signed": False,
                "installer": installer_name,
                "sha256": checksum,
            }, indent=2) + "\n", encoding="utf-8", newline="\n"
        )
    except (OSError, ValueError) as error:
        parser.exit(1, f"Artifact verification failed: {error}\n")


if __name__ == "__main__":
    main()
