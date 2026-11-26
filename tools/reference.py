"""Pinned Java artifact identity, shared by acquisition and launch tools."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "reference/java/manifest.json"


def load_reference():
    return json.loads(MANIFEST.read_text())


def artifact_path(reference):
    return ROOT / "reference/java/artifacts" / reference["artifact"]


def verify_artifact(path, reference):
    checksum = hashlib.sha256(path.read_bytes()).hexdigest()
    if checksum != reference["sha256"]:
        raise ValueError(f"JAR differs from {MANIFEST}; inspect before updating the baseline")
    return checksum
