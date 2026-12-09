"""Build Rust, run the selected contract on a disposable server, then stop it."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time

import requests

from reference import ROOT
from runner_support import (contract_selection, interrupted, protocol_case_count,
                            protocol_runtime, stop_server, suite_timeout, verify_test_report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--interactive", action="store_const", const="interactive", dest="suite",
                           help="Keep the disposable server for a manual client check; Enter stops it")
    selection.add_argument("--http-only", action="store_const", const="http", dest="suite",
                           help="Alias for --suite http")
    selection.add_argument("--suite", choices=("http", "legacy", "extended", "all", "regressions",
                                              "properties", "replay", "baseline"), default="http",
                           help="all: contract + harness + properties/replay; baseline: existing contract + harness; "
                                "regressions: correct behavior that pinned Java fails")
    selection.add_argument("--replay", type=Path, help="Run only this portable protocol corpus file")
    parser.add_argument("--property-budget", choices=("local", "ci"), default="local")
    args = parser.parse_args()
    if args.replay:
        args.suite = "replay"
        args.replay = args.replay.resolve(strict=True)
    signal.signal(signal.SIGTERM, interrupted)
    # Build before creating credentials. Cargo output and metadata never receive them.
    subprocess.run(["cargo", "build", "--workspace", "--locked"], cwd=ROOT, check=True)
    cargo = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"],
        cwd=ROOT, text=True))
    binary = Path(cargo["target_directory"]) / "debug" / "clipcascade-rs"
    reports_root = ROOT / "reports"
    reports_root.mkdir(exist_ok=True)
    reports = Path(tempfile.mkdtemp(prefix=f"rust-{args.suite}-", dir=reports_root))
    print(f"Reports: {reports}", flush=True)
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    clean_env = {key: value for key, value in os.environ.items()
                 if not key.startswith(("CLIPCASCADE_", "CC_TEST_")) and key != "PYTEST_ADDOPTS"}
    metadata = {
        "binary": binary.name,
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "cargo_lock_sha256": hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest(),
        "source_commit": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "working_tree_dirty": bool(subprocess.check_output(
            ["git", "status", "--porcelain"], cwd=ROOT, text=True).strip()),
        "rustc": subprocess.check_output(["rustc", "--version"], cwd=ROOT, text=True).strip(),
        "profile": "p2s-memory-sessions", "suite": args.suite,
        "property_budget": args.property_budget, "test_runtime": protocol_runtime(), "base_url": base,
        "settings": {"bind": f"127.0.0.1:{port}", "max_message_size_mib": 1,
                     "cookie_secure": False, "bootstrap_username": "admin"},
    }
    metadata_path = reports / "rust-server.json"
    metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
    # TemporaryDirectory is private. Neither the database nor the password survives teardown.
    with tempfile.TemporaryDirectory(prefix="clipcascade-rust-") as runtime:
        runtime_path = Path(runtime)
        password = secrets.token_urlsafe(32)
        password_file = runtime_path / "bootstrap-password"
        with os.fdopen(os.open(password_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as secret:
            secret.write(password)
        server_env = dict(clean_env)
        server_env.update(
            CLIPCASCADE_BIND=f"127.0.0.1:{port}",
            CLIPCASCADE_DATABASE_URL=f"sqlite://{runtime_path / 'server.sqlite'}",
            CLIPCASCADE_BOOTSTRAP_USERNAME="admin",
            CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(password_file),
            CLIPCASCADE_MAX_MESSAGE_SIZE_MIB="1",
            CLIPCASCADE_COOKIE_SECURE="false",
        )
        test_env = dict(clean_env, CC_TEST_ADMIN_PASSWORD=password)
        log_path = reports / "rust-server.log"
        with log_path.open("w") as log:
            process = subprocess.Popen([str(binary)], cwd=runtime,
                                       env=server_env, stdout=log, stderr=subprocess.STDOUT)
            try:
                with requests.Session() as health:
                    health.trust_env = False
                    deadline = time.monotonic() + 90
                    while True:
                        if process.poll() is not None:
                            raise RuntimeError(f"Rust server exited; see {log_path}")
                        try:
                            response = health.get(base + "/health", timeout=1)
                            if response.status_code == 200 and response.text == "OK":
                                break
                        except requests.RequestException:
                            pass
                        if time.monotonic() >= deadline:
                            raise TimeoutError(f"Rust startup timed out; see {log_path}")
                        time.sleep(0.25)
                if args.suite == "interactive":
                    connection = runtime_path / "connection.json"
                    with os.fdopen(os.open(connection, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as info:
                        json.dump({"base_url": base, "admin_user": "admin",
                                   "admin_password": password}, info)
                    print(f"Ready: {base}\nPrivate connection file: {connection}", flush=True)
                    print("Enter stops; 'restart' restarts with the same database (sessions expire).", flush=True)
                    for command in sys.stdin:
                        if command.strip() != "restart":
                            break
                        shutdown = stop_server(process, expected_exit_codes=(0,))
                        if not shutdown["shutdown_clean"]:
                            raise RuntimeError("Interactive restart: unclean server shutdown")
                        process = subprocess.Popen([str(binary)], cwd=runtime,
                                                   env=server_env, stdout=log, stderr=subprocess.STDOUT)
                        print("Restart requested; verify /health before using the server.", flush=True)
                    result = subprocess.CompletedProcess(["interactive"], 0)
                    metadata["interactive_completed"] = True
                else:
                    selection = contract_selection(args.suite)
                    result = subprocess.run(
                        [sys.executable, "-m", "pytest", *selection,
                         "--base-url", base, "--profile", "p2s-memory-sessions",
                         "--property-budget", args.property_budget,
                         "--protocol-failures", str(reports / "protocol-failures"),
                         *(["--protocol-corpus", str(args.replay)] if args.replay else []),
                         "--admin-user", "admin", "--junitxml", str(reports / "rust.xml"), "-q"],
                        cwd=ROOT, env=test_env, timeout=suite_timeout(args.suite))
                    metadata["pytest_exit_code"] = result.returncode
                    if result.returncode == 0:
                        metadata["test_report"] = verify_test_report(
                            reports / "rust.xml", expected_tests=protocol_case_count(ROOT, args.suite, args.replay))
            finally:
                metadata.update(stop_server(process, expected_exit_codes=(0,)))
                metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
            if not metadata["shutdown_clean"]:
                print(f"Rust server did not shut down cleanly; see {metadata_path}", file=sys.stderr)
                return result.returncode or 1
            return result.returncode


if __name__ == "__main__":
    sys.exit(main())
