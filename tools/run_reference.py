"""Run the shared contract against an isolated Java process, then stop it."""
import argparse
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time

import requests

from reference import ROOT, artifact_path, load_reference, verify_artifact
from runner_support import (contract_selection, interrupted, protocol_case_count,
                            protocol_runtime, stop_server, suite_timeout, verify_test_report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jar", type=Path, help="Override local path; the pinned checksum is still required")
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--http-only", action="store_const", const="http", dest="suite",
                        help="Run only the shared HTTP contract (no WebSocket or harness tests)")
    selection.add_argument("--suite", choices=("http", "legacy", "extended", "all", "regressions",
                                              "properties", "replay", "baseline"), default="all",
                           help="all: contract + harness + properties/replay; baseline: existing contract + harness; "
                                "regressions: correct behavior that pinned Java fails")
    selection.add_argument("--replay", type=Path, help="Run only this portable protocol corpus file")
    parser.add_argument("--property-budget", choices=("local", "ci"), default="local")
    args = parser.parse_args()
    if args.replay:
        args.suite = "replay"
        args.replay = args.replay.resolve(strict=True)
    signal.signal(signal.SIGTERM, interrupted)
    root = ROOT
    reference = load_reference()
    jar = (args.jar or artifact_path(reference)).resolve(strict=True)
    checksum = verify_artifact(jar, reference)
    reports = root / "reports"
    reports.mkdir(exist_ok=True)
    reports = Path(tempfile.mkdtemp(prefix="java-", dir=reports))
    print(f"Reports: {reports}", flush=True)
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("CC_", "SPRING_", "SERVER_", "APP_"))
           and key not in ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS", "PYTEST_ADDOPTS")}
    env.update(CC_PORT=str(port), CC_P2P_ENABLED="false", CC_SIGNUP_ENABLED="false",
               CC_DONATIONS_ENABLED="false", CC_SESSION_PERSISTENCE_ENABLED="false",
               CC_EXTERNAL_BROKER_ENABLED="false", CC_BFA_CACHE_ENABLED="false",
               CC_MAX_MESSAGE_SIZE_IN_MiB="1", CC_TEST_ADMIN_PASSWORD="admin123")
    metadata = {"artifact": jar.name, "sha256": checksum, "release": reference["release"],
                "source_commit": reference["source_commit"], "artifact_url": reference["url"],
                "repository": reference["repository"], "provenance_note": reference["note"],
                "base_url": base, "java": subprocess.check_output(["java", "-version"],
                stderr=subprocess.STDOUT, text=True, env=env).strip(),
                "profile": "p2s-memory-sessions", "suite": args.suite,
                "property_budget": args.property_budget, "test_runtime": protocol_runtime(),
                "settings": {key: value for key, value in env.items()
                             if key.startswith("CC_") and key != "CC_TEST_ADMIN_PASSWORD"}}
    (reports / "java-reference.json").write_text(json.dumps(metadata, indent=2) + "\n")
    with tempfile.TemporaryDirectory(prefix="clipcascade-reference-") as runtime:
        with (reports / "java-server.log").open("w") as log:
            process = subprocess.Popen(["java", "-jar", str(jar), "--server.address=127.0.0.1"],
                                       cwd=runtime, env=env, stdout=log, stderr=subprocess.STDOUT)
            try:
                with requests.Session() as health:
                    health.trust_env = False
                    deadline = time.monotonic() + 90
                    while True:
                        if process.poll() is not None:
                            raise RuntimeError(f"Java server exited; see {reports / 'java-server.log'}")
                        try:
                            response = health.get(base + "/health", timeout=1)
                            if response.status_code == 200 and response.text == "OK":
                                break
                        except requests.RequestException:
                            pass
                        if time.monotonic() >= deadline:
                            raise TimeoutError(f"Java startup timed out; see {reports / 'java-server.log'}")
                        time.sleep(0.25)
                selection = contract_selection(args.suite)
                result = subprocess.run([sys.executable, "-m", "pytest", *selection,
                                       "--base-url", base, "--profile", "p2s-memory-sessions",
                                       "--property-budget", args.property_budget,
                                       "--protocol-failures", str(reports / "protocol-failures"),
                                       *(["--protocol-corpus", str(args.replay)] if args.replay else []),
                                       "--junitxml", str(reports / "java.xml"), "-q"],
                                      cwd=root, env=env, timeout=suite_timeout(args.suite))
                metadata["pytest_exit_code"] = result.returncode
                if result.returncode == 0:
                    metadata["test_report"] = verify_test_report(
                        reports / "java.xml", expected_tests=protocol_case_count(ROOT, args.suite, args.replay))
            finally:
                # The JVM runs its shutdown hooks and exits 128 + SIGTERM on Unix.
                metadata.update(stop_server(process, expected_exit_codes=(0, 128 + signal.SIGTERM)))
                (reports / "java-reference.json").write_text(json.dumps(metadata, indent=2) + "\n")
            if not metadata["shutdown_clean"]:
                print(f"Java server did not shut down cleanly; see {reports / 'java-reference.json'}",
                      file=sys.stderr)
                return result.returncode or 1
            return result.returncode


if __name__ == "__main__":
    sys.exit(main())
