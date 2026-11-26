"""Download the pinned release JAR, verifying SHA-256 before installing it."""
import os
from pathlib import Path
import shutil
import tempfile
import urllib.request

from reference import artifact_path, load_reference, verify_artifact


def main():
    reference = load_reference()
    destination = artifact_path(reference)
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists():
        verify_artifact(destination, reference)
        print(f"Verified existing artifact: {destination}")
        return
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(dir=destination.parent, suffix=".part", delete=False) as out:
            temporary = Path(out.name)
            with urllib.request.urlopen(reference["url"], timeout=60) as response:
                shutil.copyfileobj(response, out)
        verify_artifact(temporary, reference)
        os.replace(temporary, destination)
        print(f"Downloaded and verified: {destination}")
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
