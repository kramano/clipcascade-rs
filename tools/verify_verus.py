#!/usr/bin/env python3
"""Install pinned upstream Verus, or verify the actual server library.

Uses only Python's standard library (Python >= 3.9), curl, unzip and rustup.
Normal verification is offline and never implicitly installs dependencies.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
PINS = json.loads((ROOT / "tools/verus-toolchain.json").read_text())


def configuration():
    host = f"{platform.system()}-{platform.machine()}"
    if host not in PINS["platforms"]:
        raise SystemExit(f"Unsupported Verus host: {host}")
    selected = PINS["platforms"][host]
    directory = ROOT / "target/verus" / f"verus-{selected['asset']}"
    return selected, directory


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def install(selected, directory):
    cache = directory.parent
    cache.mkdir(parents=True, exist_ok=True)
    name = f"verus-{PINS['version']}-{selected['asset']}.zip"
    archive = cache / name
    if not archive.exists():
        partial = archive.with_suffix(".zip.partial")
        url = (
            "https://github.com/verus-lang/verus/releases/download/release/"
            f"{PINS['version']}/{name}"
        )
        subprocess.run(
            ["curl", "--fail", "--location", "--retry", "3", url, "-o", str(partial)],
            check=True,
        )
        if sha256(partial) != selected["sha256"]:
            raise SystemExit(f"SHA-256 mismatch: {partial}")
        partial.replace(archive)
    if sha256(archive) != selected["sha256"]:
        raise SystemExit(f"SHA-256 mismatch: {archive}")
    subprocess.run(["unzip", "-q", "-o", str(archive), "-d", str(cache)], check=True)
    # curl downloads are normally not quarantined. If they are, use the inspected
    # upstream script, which removes only com.apple.quarantine on Verus files.
    if platform.system() == "Darwin":
        subprocess.run(["bash", str(directory / "macos_allow_gatekeeper.sh")], check=True)
    subprocess.run(
        ["rustup", "toolchain", "install", f"{PINS['rust']}-{selected['target']}",
         "--profile", "minimal", "--component", "rustfmt"],
        check=True,
    )


def check_pins(directory):
    metadata_path = directory / "version.json"
    if not metadata_path.exists():
        raise SystemExit("Verus is not installed. Run: python3 tools/verify_verus.py --install")
    metadata = json.loads(metadata_path.read_text())["verus"]
    if metadata["version"] != PINS["version"] or metadata["commit"] != PINS["commit"]:
        raise SystemExit("Installed Verus differs from tools/verus-toolchain.json; reinstall it")
    manifest = (ROOT / "server/Cargo.toml").read_text()
    if f'vstd = "={PINS["vstd"]}"' not in manifest:
        raise SystemExit("Cargo vstd dependency differs from the Verus pin")
    if f'channel = "{PINS["rust"]}"' not in (ROOT / "rust-toolchain.toml").read_text():
        raise SystemExit("Rust toolchain differs from the Verus pin")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--install", action="store_true", help="download, checksum and install pinned tools")
    parser.add_argument("--source", type=Path, default=ROOT / "server/src/lib.rs",
                        help="crate root, also used for isolated mutation checks")
    args = parser.parse_args()
    selected, directory = configuration()
    if args.install:
        install(selected, directory)
    check_pins(directory)
    env = os.environ.copy()
    env["RUSTUP_TOOLCHAIN"] = f"{PINS['rust']}-{selected['target']}"
    executable = str(directory / "verus")
    subprocess.run([executable, "--version"], env=env, check=True)
    if args.install:
        return 0
    command = [executable, str(args.source.resolve()), "--crate-type=lib",
               "--edition=2024", f"--target={selected['target']}",
               "--no-cheating", "--time"]
    print("Verifying:", " ".join(command), flush=True)
    return subprocess.run(command, cwd=ROOT, env=env).returncode


if __name__ == "__main__":
    sys.exit(main())
