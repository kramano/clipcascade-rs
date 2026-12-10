"""Run isolated Java/Rust P2P profiles or check an explicit disposable endpoint."""
import argparse
import hashlib
import secrets
from collections import Counter
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from urllib.parse import urlsplit

import requests

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tools.reference import ROOT, artifact_path, load_reference, verify_artifact
from tools.runner_support import interrupted, protocol_runtime, stop_server, verify_test_report
from tests.support.p2p_fixtures import ORIGIN, PROFILE, STUN

SUITES = {
    "fixed": ["test_fixed.py", "test_revocation.py"],
    "generated": ["test_generated.py"],
    "slow": ["test_slow.py"],
    "limits": ["test_limits.py"],
    "rate": ["test_rate.py"],
    "regressions": ["test_regressions.py"],
    "races": ["test_races.py"],
    "spoofing": ["test_spoofing.py"],
}


def selection(suite):
    files = SUITES[suite] if suite != "all" else SUITES["fixed"] + SUITES["generated"] + SUITES["slow"]
    return ["tests/p2p/" + file for file in files]


def configuration(args):
    if args.global_cap < -1 or args.user_cap < -1:
        raise ValueError("Connection caps must be -1 (unlimited) or nonnegative")
    if args.suite in ("fixed", "generated", "slow", "all", "races", "spoofing") and (args.global_cap, args.user_cap, args.rate) != (-1, -1, -1):
        raise ValueError("Use the limits/rate suites for constrained profiles")
    if args.suite == "rate" and args.rate not in (-1, 0, 1):
        raise ValueError("The rate boundary suite supports disabled (-1/0) or 1 message/second")
    if args.suite == "regressions" and (args.user_cap, args.global_cap) != (0, -1):
        raise ValueError("The zero-user-cap regression requires --user-cap 0 --global-cap -1")
    if args.suite == "limits" and (args.global_cap, args.user_cap) not in ((0, -1), (1, -1), (2, -1), (-1, 1), (-1, 2), (2, 1)):
        raise ValueError("Unsupported limits matrix point")
    return {"CC_P2P_ENABLED": "true", "CC_SIGNUP_ENABLED": "false",
            "CC_DONATIONS_ENABLED": "false", "CC_SESSION_PERSISTENCE_ENABLED": "false",
            "CC_EXTERNAL_BROKER_ENABLED": "false", "CC_BFA_CACHE_ENABLED": "false",
            "CC_MAX_MESSAGE_SIZE_IN_MiB": "1", "CC_ALLOWED_ORIGINS": ORIGIN,
            "CC_P2P_STUN_URL": STUN, "CC_MAX_WS_GLOBAL_CONNECTIONS": str(args.global_cap),
            "CC_MAX_WS_CONNECTIONS_PER_USER": str(args.user_cap),
            "CC_P2P_SIGNALING_RATE_LIMIT_PER_SEC": str(args.rate)}


def verify_report(path, nodes):
    counts = verify_test_report(path, expected_tests=len(nodes))
    expected = Counter((node.split("::")[0][:-3].replace("/", "."), node.split("::", 1)[1]) for node in nodes)
    actual = Counter((case.get("classname"), case.get("name")) for case in ET.parse(path).getroot().iter("testcase"))
    if actual != expected:
        raise RuntimeError("JUnit case identities differ from independently collected selection")
    return counts


def run_pytest(command, env, timeout, metadata=None, metadata_path=None):
    process = subprocess.Popen(command, cwd=ROOT, env=env)
    try:
        if metadata is not None:
            metadata["pytest_pid"] = process.pid
            metadata["phase"] = "running-tests"
            if metadata_path is not None:
                metadata_path.write_text(json.dumps(metadata, indent=2) + "\n")
        return process.wait(timeout=timeout)
    finally:
        if process.poll() is None:
            cleanup = stop_server(process, expected_exit_codes=(0, -signal.SIGTERM))
            if metadata is not None:
                metadata["pytest_cleanup"] = cleanup
        if metadata is not None:
            metadata["pytest_stopped"] = process.poll() is not None


def wait_ready(process, base, timeout=90):
    with requests.Session() as health:
        health.trust_env = False
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError("Server exited during startup")
            try:
                response = health.get(base + "/health", timeout=1)
                if response.status_code == 200 and response.text == "OK":
                    return
            except requests.RequestException:
                pass
            time.sleep(0.25)
    raise TimeoutError("Server startup exceeded bounded deadline")


def main(default_server="java"):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", choices=["java", "rust"], default=default_server)
    parser.add_argument("--jar", type=Path)
    parser.add_argument("--base-url", help="Already configured disposable server; never starts a JVM")
    parser.add_argument("--profile", choices=[PROFILE], default=PROFILE)
    parser.add_argument("--suite", choices=[*SUITES, "all"], default="fixed")
    parser.add_argument("--global-cap", type=int, default=-1)
    parser.add_argument("--user-cap", type=int, default=-1)
    parser.add_argument("--rate", type=int, default=-1)
    parser.add_argument("--replay", type=Path)
    args = parser.parse_args()
    try:
        settings = configuration(args)
    except ValueError as error:
        parser.error(str(error))
    if args.replay and args.suite != "generated":
        parser.error("--replay requires --suite generated")
    if args.base_url:
        parsed = urlsplit(args.base_url)
        if parsed.scheme not in ("http", "https") or not parsed.netloc or parsed.username or parsed.query or parsed.fragment:
            parser.error("--base-url must be HTTP(S), without credentials, query or fragment")
    if args.server == "rust" and args.jar:
        parser.error("--jar is only valid for Java")
    if args.base_url and args.jar:
        parser.error("--jar and --base-url are mutually exclusive")
    if args.base_url and not os.environ.get("CC_TEST_ADMIN_PASSWORD"):
        parser.error("External disposable endpoint requires CC_TEST_ADMIN_PASSWORD")
    binary = None
    if args.server == "rust" and not args.base_url:
        subprocess.run(["cargo", "build", "--workspace", "--locked"], cwd=ROOT, check=True)
        cargo = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=ROOT))
        binary = Path(cargo["target_directory"]) / "debug" / "clipcascade-rs"
    for sig in (signal.SIGTERM, signal.SIGINT):
        signal.signal(sig, interrupted)
    reports_root = ROOT / "reports"
    reports_root.mkdir(exist_ok=True)
    reports = Path(tempfile.mkdtemp(prefix="p2p-", dir=reports_root))
    print(f"Reports: {reports}", flush=True)
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("CLIPCASCADE_", "CC_", "SPRING_", "SERVER_", "APP_"))
           and key not in ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS", "PYTEST_ADDOPTS", "PYTEST_PLUGINS")}
    env.update(settings)
    env["PYTEST_DISABLE_PLUGIN_AUTOLOAD"] = "1"
    env["PYTHONPYCACHEPREFIX"] = str(ROOT / "target/p2p-pycache")
    env["CC_TEST_ADMIN_PASSWORD"] = os.environ.get("CC_TEST_ADMIN_PASSWORD", "admin123") if args.base_url else "admin123"
    metadata = {"profile": args.profile, "suite": args.suite, "settings_requested": settings,
                "external": bool(args.base_url), "test_runtime": protocol_runtime(),
                "profile_validation": "Required by authenticated HTTP and network assertions; external settings are not changed"}
    metadata["server"] = args.server
    process = None
    result = 1
    started = time.monotonic()
    runtime_context = tempfile.TemporaryDirectory(prefix="clipcascade-p2p-")
    with runtime_context as runtime:
        try:
            if args.base_url:
                base = args.base_url.rstrip("/")
            elif binary is not None:
                with socket.socket() as reservation:
                    reservation.bind(("127.0.0.1", 0))
                    port = reservation.getsockname()[1]
                base = f"http://127.0.0.1:{port}"
                password = secrets.token_urlsafe(32)
                secret = Path(runtime) / "password"
                with os.fdopen(os.open(secret, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
                    file.write(password)
                env["CC_TEST_ADMIN_PASSWORD"] = password
                rust_settings = {
                    "CLIPCASCADE_BIND": f"127.0.0.1:{port}",
                    "CLIPCASCADE_DATABASE_URL": f"sqlite://{runtime}/server.sqlite",
                    "CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE": str(secret),
                    "CLIPCASCADE_BOOTSTRAP_USERNAME": "admin",
                    "CLIPCASCADE_SESSION_PERSISTENCE_ENABLED": "false",
                    "CLIPCASCADE_COOKIE_SECURE": "false",
                    "CLIPCASCADE_MAX_MESSAGE_SIZE_MIB": "1",
                    "CLIPCASCADE_P2P_ENABLED": "true", "CLIPCASCADE_P2P_STUN_URL": STUN,
                    "CLIPCASCADE_ALLOWED_ORIGINS": ORIGIN,
                    "CLIPCASCADE_MAX_WS_GLOBAL_CONNECTIONS": str(args.global_cap),
                    "CLIPCASCADE_MAX_WS_CONNECTIONS_PER_USER": str(args.user_cap),
                    "CLIPCASCADE_P2P_SIGNALING_RATE_LIMIT_PER_SEC": str(args.rate),
                }
                env.update(rust_settings)
                metadata.update(binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                    source_commit=subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                    working_tree_dirty=bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT)),
                    effective_settings=rust_settings, port=port, runtime_directory=runtime)
                with open(Path(runtime) / "server.log", "w") as log:
                    process = subprocess.Popen([str(binary)], cwd=runtime, env=env, stdout=log, stderr=subprocess.STDOUT)
                metadata["server_pid"] = process.pid
                wait_ready(process, base)
            else:
                reference = load_reference()
                jar = (args.jar or artifact_path(reference)).resolve(strict=True)
                checksum = verify_artifact(jar, reference)
                metadata["reference"] = {**reference, "verified_sha256": checksum}
                metadata["java"] = subprocess.check_output(["java", "-version"], stderr=subprocess.STDOUT, text=True, env=env).strip()
                with socket.socket() as reservation:
                    reservation.bind(("127.0.0.1", 0))
                    port = reservation.getsockname()[1]
                base = f"http://127.0.0.1:{port}"
                env["CC_PORT"] = str(port)
                metadata["port"] = port
                metadata["runtime_directory"] = runtime
                with open(Path(runtime) / "server.log", "w") as log:
                    process = subprocess.Popen(["java", "-jar", str(jar), "--server.address=127.0.0.1"], cwd=runtime,
                                               env=env, stdout=log, stderr=subprocess.STDOUT)
                metadata["server_pid"] = process.pid
                wait_ready(process, base)
            metadata["base_url"] = base
            selected = ["tests/p2p/test_generated.py::test_portable_replay"] if args.replay else selection(args.suite)
            command = [sys.executable, "-m", "pytest", "--confcutdir=tests/p2p", "-p", "tests.support.p2p_fixtures",
                       *selected, "--p2p-url", base, "--p2p-profile", args.profile,
                       "--p2p-global-cap", str(args.global_cap), "--p2p-user-cap", str(args.user_cap),
                       "--p2p-rate", str(args.rate), "--p2p-artifacts", str(reports), "-q", "--tb=short"]
            if args.replay:
                command += ["--p2p-replay", str(args.replay.resolve(strict=True))]
            collection = subprocess.run([*command, "--collect-only"], env=env, cwd=ROOT,
                                        capture_output=True, text=True, timeout=30)
            nodes = [line for line in collection.stdout.splitlines() if line.startswith("tests/p2p/") and "::" in line]
            if collection.returncode or not nodes:
                raise RuntimeError("P2P collection failed or empty: " + collection.stdout + collection.stderr)
            metadata["collected"] = nodes
            result = run_pytest([*command, "--junitxml", str(reports / "p2p.xml")], env,
                                timeout=600 if args.suite == "all" else 240, metadata=metadata,
                                metadata_path=reports / "run.json")
            metadata["pytest_exit_code"] = result
            if result == 0:
                metadata["test_report"] = verify_report(reports / "p2p.xml", nodes)
        except BaseException as error:
            metadata["error"] = type(error).__name__
            raise
        finally:
            if process is not None:
                metadata.update(stop_server(process, expected_exit_codes=(0,) if binary is not None else (0, 128 + signal.SIGTERM)))
                log = Path(runtime) / "server.log"
                # Runtime log is local evidence, never a portable scenario. Redact bootstrap secret.
                (reports / "server.log").write_text(log.read_text(errors="replace").replace(env["CC_TEST_ADMIN_PASSWORD"], "<redacted>"))
            metadata["phase"] = "finished"
            metadata["elapsed_seconds"] = round(time.monotonic() - started, 3)
            runtime_context.cleanup()
            metadata["runtime_removed"] = not Path(runtime).exists()
            (reports / "run.json").write_text(json.dumps(metadata, indent=2) + "\n")
    if process is not None and not metadata["shutdown_clean"]:
        return result or 1
    return result


if __name__ == "__main__":
    sys.exit(main())
