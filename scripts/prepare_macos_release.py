"""Stage two verified native macOS DMGs for an unpublished Release draft."""
import argparse
import hashlib
import re
import shutil
from pathlib import Path


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def prepare(source, destination, version):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError(f"Invalid release version: {version}")
    verified = []
    for arch, suffix in (("arm64", "aarch64"), ("x86_64", "x64")):
        folder = source / f"Trove-{version}-macOS-{arch}"
        name = f"Trove_{version}_{suffix}.dmg"
        dmg = folder / name
        sums = folder / "SHA256SUMS.txt"
        if not dmg.is_file() or dmg.is_symlink() or not sums.is_file() or sums.is_symlink():
            raise ValueError(f"Missing regular DMG or SHA256 file for {arch}")
        line = sums.read_text(encoding="utf-8").strip()
        match = re.fullmatch(r"([0-9a-f]{64}) [ *](?:\./)?" + re.escape(name), line)
        digest = sha256(dmg)
        if not match or match.group(1) != digest:
            raise ValueError(f"SHA256 mismatch or invalid manifest for {name}")
        verified.append((dmg, digest))

    # Do not prepare any assets unless both native artifacts validate.
    destination.mkdir(parents=True, exist_ok=False)
    for dmg, _ in verified:
        shutil.copyfile(dmg, destination / dmg.name)
    (destination / "SHA256SUMS.txt").write_text(
        "".join(f"{digest}  {dmg.name}\n" for dmg, digest in verified),
        encoding="utf-8",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--version", required=True)
    args = parser.parse_args()
    prepare(args.source, args.destination, args.version)


if __name__ == "__main__":
    main()
