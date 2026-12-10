"""Opt-in real-process failure audit: python -m tests.support.p2p_process_audit --jar FILE.

Not pytest discovery: creates disposable Java/Rust processes and requires loopback access.
"""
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

from tools.reference import ROOT, load_reference, verify_artifact
from tools.run_reference_p2p import configuration, wait_ready
from tools.runner_support import stop_server


def gone(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def refused(port):
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1):
            return False
    except OSError:
        return True


def report_path(output):
    return Path(next(line.split("Reports: ", 1)[1] for line in output.splitlines() if line.startswith("Reports: ")))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", choices=["java", "rust"], default="java")
    parser.add_argument("--jar", type=Path)
    args = parser.parse_args()
    if args.server == "java" and not args.jar:
        parser.error("Java requires --jar")
    jar = args.jar.resolve(strict=True) if args.jar else None
    checksum = verify_artifact(jar, load_reference()) if jar else None
    binary = None
    if args.server == "rust":
        subprocess.run(["cargo", "build", "--workspace", "--locked"], cwd=ROOT, check=True)
        cargo = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=ROOT))
        binary = Path(cargo["target_directory"]) / "debug" / "clipcascade-rs"
    audit = Path(tempfile.mkdtemp(prefix="p2p-audit-", dir=ROOT / "reports"))
    result = {"verified_sha256": checksum}
    command = [sys.executable, str(ROOT / "tools/run_reference_p2p.py"), "--server", args.server]
    log = audit / "interruption.log"
    with log.open("w") as output:
        runner = subprocess.Popen([*command, *(["--jar", str(jar)] if jar else []), "--suite", "slow"], cwd=ROOT,
                                  stdout=output, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                assert runner.poll() is None, "Runner exited before interruption boundary"
                lines = log.read_text()
                if "Reports: " in lines:
                    path = report_path(lines)
                    metadata_file = path / "run.json"
                    if metadata_file.exists():
                        try:
                            state = json.loads(metadata_file.read_text())
                        except json.JSONDecodeError:
                            continue  # A bounded poll may overlap the snapshot write.
                        if state.get("phase") == "running-tests":
                            break
                time.sleep(0.05)
            else:
                raise TimeoutError("Runner never started pytest")
            runner.send_signal(signal.SIGTERM)
            rc = runner.wait(timeout=30)
        finally:
            if runner.poll() is None:
                stop_server(runner, expected_exit_codes=(143,))
    meta = json.loads((path / "run.json").read_text())
    assert rc == 143 and meta["error"] == "SystemExit"
    assert meta["server_stopped"] and meta["shutdown_clean"] and meta["pytest_stopped"]
    assert gone(meta["server_pid"]) and gone(meta["pytest_pid"])
    assert refused(meta["port"]) and not Path(meta["runtime_directory"]).exists() and meta["runtime_removed"]
    result["interruption"] = {"report": str(path.relative_to(ROOT)), "exit": rc,
        "server_and_pytest_gone": True, "port_refused": True, "runtime_removed": True}

    for enabled in (False, True):
        with tempfile.TemporaryDirectory(prefix="p2p-external-audit-") as runtime:
            with socket.socket() as reserve:
                reserve.bind(("127.0.0.1", 0))
                port = reserve.getsockname()[1]
            base = f"http://127.0.0.1:{port}"
            env = {key: value for key, value in os.environ.items()
                   if not key.startswith(("CLIPCASCADE_", "CC_", "APP_", "SPRING_", "SERVER_"))
                   and key not in ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS")}
            env.update(configuration(argparse.Namespace(global_cap=-1, user_cap=-1, rate=-1, suite="generated")))
            env.update(CC_P2P_ENABLED=str(enabled).lower(), CC_PORT=str(port), CC_TEST_ADMIN_PASSWORD="admin123")
            launch = ["java", "-jar", str(jar), "--server.address=127.0.0.1"]
            if binary:
                secret = Path(runtime) / "password"
                with os.fdopen(os.open(secret, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
                    file.write("admin123")
                env.update(CLIPCASCADE_BIND=f"127.0.0.1:{port}",
                    CLIPCASCADE_DATABASE_URL=f"sqlite://{runtime}/db",
                    CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
                    CLIPCASCADE_P2P_ENABLED=str(enabled).lower(),
                    CLIPCASCADE_ALLOWED_ORIGINS=env["CC_ALLOWED_ORIGINS"],
                    CLIPCASCADE_P2P_STUN_URL=env["CC_P2P_STUN_URL"])
                launch = [str(binary)]
            with open(Path(runtime) / "server.log", "w") as output:
                server = subprocess.Popen(launch, cwd=runtime,
                                          env=env, stdout=output, stderr=subprocess.STDOUT)
            try:
                wait_ready(server, base)
                with (audit / ("external-p2p.log" if enabled else "wrong-mode.log")).open("w") as output:
                    runner = subprocess.Popen([*command, "--base-url", base, "--suite", "generated"], cwd=ROOT,
                                              env=env, stdout=output, stderr=subprocess.STDOUT)
                    try:
                        rc = runner.wait(timeout=120)
                    finally:
                        if runner.poll() is None:
                            stop_server(runner, expected_exit_codes=(143,))
                path = report_path((audit / ("external-p2p.log" if enabled else "wrong-mode.log")).read_text())
                meta = json.loads((path / "run.json").read_text())
                assert rc == (0 if enabled else 1)
                assert meta["external"] and server.poll() is None
                if not enabled:
                    assert "Endpoint is not P2P" in (path / "p2p.xml").read_text()
                result["external_p2p" if enabled else "wrong_mode"] = {
                    "report": str(path.relative_to(ROOT)), "exit": rc, "caller_process_preserved": True}
            finally:
                stopped = stop_server(server, expected_exit_codes=(0, 143))
                assert stopped["shutdown_clean"] and refused(port)
        assert not Path(runtime).exists()
    (audit / "audit.json").write_text(json.dumps(result, indent=2) + "\n")
    print(f"Audit: {audit}")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
