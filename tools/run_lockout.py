"""Run identical HTTP lockout scenarios against disposable Rust or pinned Java."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile

import pytest

from reference import ROOT, artifact_path, load_reference, verify_artifact
from restart_server import RestartServer
from runner_support import interrupted, verify_test_report


POLICY = {"MAX_ATTEMPTS_PER_IP": 2, "MAX_UNIQUE_IP_ATTEMPTS": 2,
          "LOCK_TIMEOUT_SECONDS": 2, "LOCK_TIMEOUT_SCALING_FACTOR": 1}


class Servers:
    def __init__(self, kind, executable, reports, java_write_delay_ms):
        self.kind, self.executable, self.reports = kind, executable, reports
        self.java_write_delay_ms = java_write_delay_ms

    @pytest.fixture
    def lockout_server(self, request):
        instances = []

        def create(*, persistent=False, trusted_proxy=True, limits=None):
            path = self.reports / f"{request.node.name}-{len(instances)}"
            server = RestartServer(self.kind, self.executable, path, persistent=persistent, lockout={**POLICY, **(limits or {})}, trusted_proxy=trusted_proxy, java_write_delay_ms=self.java_write_delay_ms)
            instances.append(server)
            return server

        yield create
        errors = []
        for server in reversed(instances):
            try:
                server.close()
            except Exception as error:
                errors.append(str(error))
        assert not errors, "Server teardown failed: " + "; ".join(errors)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", choices=("rust", "java"), required=True)
    parser.add_argument("--jar", type=Path)
    parser.add_argument("-k", default="")
    parser.add_argument("--suite", choices=("shared", "regressions"), default="shared")
    parser.add_argument("--java-write-delay-ms", type=int, default=0,
                        help="H2 log flush delay; durable profile uses 0, 500 reproduces the Java default")
    args = parser.parse_args()
    if args.java_write_delay_ms < 0:
        parser.error("--java-write-delay-ms must be nonnegative")
    signal.signal(signal.SIGTERM, interrupted)
    if args.server == "rust":
        subprocess.run(["cargo", "build", "--workspace", "--locked"], cwd=ROOT, check=True)
        cargo = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=ROOT))
        executable = Path(cargo["target_directory"]) / "debug" / "clipcascade-rs"
        identity = {"source_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                    "working_tree_dirty": bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT)),
                    "cargo_lock_sha256": hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest(),
                    "rustc": subprocess.check_output(["rustc", "--version"], cwd=ROOT, text=True).strip()}
    else:
        reference = load_reference()
        executable = (args.jar or artifact_path(reference)).resolve(strict=True)
        verify_artifact(executable, reference)
        identity = {**reference, "java": subprocess.check_output(["java", "-version"], stderr=subprocess.STDOUT, text=True).strip()}
    reports_root = ROOT / "reports"
    reports_root.mkdir(exist_ok=True)
    reports = Path(tempfile.mkdtemp(prefix=f"lockout-{args.server}-{args.suite}-", dir=reports_root))
    metadata = {**identity, "server": args.server, "binary_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
                "profile": "p2s-memory-sessions", "suite": args.suite, "lockout_settings": POLICY, "selection": args.k,
                "profile_transitions": "per-instance lifecycle.json", "python": sys.version}
    print(f"Reports: {reports}", flush=True)
    sys.path.insert(0, str(ROOT))
    os.environ.pop("PYTEST_ADDOPTS", None)
    metadata_path = reports / "run.json"
    metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
    try:
        result = pytest.main([str(ROOT / ("tests/lockout" if args.suite == "shared" else "tests/lockout_regressions")), "--profile", "p2s-memory-sessions",
                              "-q", "-k", args.k, "--junitxml", str(reports / "lockout.xml")],
                             plugins=[Servers(args.server, executable, reports, args.java_write_delay_ms)])
        metadata["pytest_exit_code"] = int(result)
        if result == 0:
            metadata["test_report"] = verify_test_report(reports / "lockout.xml", expected_tests=None if args.k else (5 if args.suite == "shared" else 3))
        return int(result)
    except BaseException as error:
        metadata["runner_error"] = type(error).__name__
        raise
    finally:
        metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")



if __name__ == "__main__":
    sys.exit(main())
