"""Exercise bootstrap failures and real-process HTTP/WebSocket shutdown."""
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import selectors
import signal
import socket
import subprocess
import sys
import tempfile
import time
import websocket

from reference import ROOT
from runner_support import interrupted

sys.path.insert(0, str(ROOT))
from tests.support.client import HttpClient, StompClient


DRAIN_SECONDS = 10


def check(condition, message):
    if not condition:
        raise AssertionError(message)


def assert_no_credentials(output, password):
    check(password not in output, "Server log exposed the bootstrap password")
    wire = hashlib.sha3_512(password.encode()).hexdigest()
    check(wire not in output, "Server log exposed the wire credential")


def command_environment(directory, password):
    secret = directory / "bootstrap-password"
    with os.fdopen(os.open(secret, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
        file.write(password)
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(("CLIPCASCADE_", "CC_TEST_"))}
    env.update(
        CLIPCASCADE_BIND="127.0.0.1:0",
        CLIPCASCADE_DATABASE_URL=f"sqlite://{directory / 'server.sqlite'}",
        CLIPCASCADE_BOOTSTRAP_USERNAME="admin",
        CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
        CLIPCASCADE_COOKIE_SECURE="false",
    )
    return env, secret


def failed_start(binary, directory, env, password):
    result = subprocess.run([str(binary)], cwd=directory, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=20)
    check(result.returncode != 0, "Invalid startup unexpectedly succeeded")
    assert_no_credentials(result.stdout, password)


def start(binary, directory, env):
    process = subprocess.Popen([str(binary)], cwd=directory, env=env, text=True,
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    # Readiness is an observed event, not an arbitrary startup sleep.
    selector = selectors.DefaultSelector()
    selector.register(process.stdout, selectors.EVENT_READ)
    try:
        check(bool(selector.select(timeout=20)), "Server readiness deadline expired")
        line = process.stdout.readline()
        match = re.fullmatch(
            r"ClipCascade HTTP listening on 127\.0\.0\.1:(\d+) \(p2s-memory-sessions\)\n", line)
        check(match is not None, "Server failed before reporting readiness")
        port = int(match.group(1))
        with closing(HttpClient(f"http://127.0.0.1:{port}")) as client:
            response = client.request("GET", "/health")
            check(response.status_code == 200 and response.text == "OK", "Health readiness failed")
        return process, port, line
    except BaseException:
        process.kill()
        process.wait(timeout=5)
        raise
    finally:
        selector.close()


def stop(process):
    if process.poll() is None:
        process.kill()
    process.wait(timeout=5)
    process.stdout.close()


def main():
    signal.signal(signal.SIGTERM, interrupted)
    subprocess.run(["cargo", "build", "--workspace", "--locked"], cwd=ROOT, check=True)
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version=1"], cwd=ROOT, text=True))
    binary = Path(metadata["target_directory"]) / "debug" / "clipcascade-server"
    passed = []
    with tempfile.TemporaryDirectory(prefix="clipcascade-lifecycle-") as temporary:
        root = Path(temporary)
        password = secrets.token_urlsafe(32)

        directory = root / "busy-port"
        directory.mkdir()
        env, _ = command_environment(directory, password)
        with socket.socket() as busy:
            busy.bind(("127.0.0.1", 0))
            busy.listen()
            env["CLIPCASCADE_BIND"] = f"127.0.0.1:{busy.getsockname()[1]}"
            failed_start(binary, directory, env, password)
        check(not (directory / "server.sqlite").exists(), "Bind failure mutated the database")
        passed.append("busy port does not create or bootstrap the database")

        directory = root / "missing-bootstrap"
        directory.mkdir()
        env, _ = command_environment(directory, password)
        del env["CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE"]
        failed_start(binary, directory, env, password)
        passed.append("empty database requires explicit bootstrap credentials")

        directory = root / "insecure-bootstrap"
        directory.mkdir()
        env, secret = command_environment(directory, password)
        secret.chmod(0o644)
        failed_start(binary, directory, env, password)
        check(not (directory / "server.sqlite").exists(), "Invalid secret permissions mutated the database")
        passed.append("bootstrap file permissions are enforced")

        directory = root / "normal-shutdown"
        directory.mkdir()
        env, _ = command_environment(directory, password)
        process, port, startup = start(binary, directory, env)
        try:
            with closing(HttpClient(f"http://127.0.0.1:{port}")) as client:
                client.login("admin", password)
            process.terminate()
            remaining, _ = process.communicate(timeout=5)
            check(process.returncode == 0, "Normal SIGTERM was not clean")
            assert_no_credentials(startup + remaining, password)
            passed.append("bootstrap authenticates through HTTP and normal SIGTERM exits cleanly")
        finally:
            stop(process)

        directory = root / "active-websocket-shutdown"
        directory.mkdir()
        env, _ = command_environment(directory, password)
        process, port, startup = start(binary, directory, env)
        try:
            with closing(HttpClient(f"http://127.0.0.1:{port}")) as client:
                client.login("admin", password)
                with closing(StompClient(client)) as connected:
                    # CONNECTED is the readiness event; keep a second upgraded
                    # connection waiting for CONNECT throughout shutdown.
                    with closing(websocket.create_connection(
                            f"ws://127.0.0.1:{port}/clipsocket",
                            cookie=client.websocket_cookie(), timeout=5,
                            http_no_proxy=["127.0.0.1"])) as pending:
                        process.terminate()
                        for transport in [connected.ws, pending]:
                            try:
                                opcode, _ = transport.recv_data()
                                check(opcode == websocket.ABNF.OPCODE_CLOSE,
                                      "Socket produced data after shutdown instead of closing")
                            except (websocket.WebSocketConnectionClosedException, ConnectionResetError):
                                pass
                        remaining, _ = process.communicate(timeout=5)
                        check(process.returncode == 0, "SIGTERM with active sockets was not clean")
                        assert_no_credentials(startup + remaining, password)
                        passed.append("SIGTERM closes connected and pre-CONNECT sockets without a client handshake")
        finally:
            stop(process)

        directory = root / "stalled-body"
        directory.mkdir()
        env, _ = command_environment(directory, password)
        process, port, startup = start(binary, directory, env)
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=5) as stalled:
                stalled.sendall(
                    b"POST /login HTTP/1.1\r\nHost: localhost\r\n"
                    b"Content-Type: application/x-www-form-urlencoded\r\n"
                    b"Content-Length: 100\r\nExpect: 100-continue\r\n\r\n")
                interim = stalled.recv(4096)
                check(interim.startswith(b"HTTP/1.1 100 Continue"),
                      "Did not observe the handler waiting for the request body")
                stalled.sendall(b"x")
                started = time.monotonic()
                process.terminate()
                remaining, _ = process.communicate(timeout=DRAIN_SECONDS + 5)
                elapsed = time.monotonic() - started
                check(process.returncode == 0, "SIGTERM with stalled body did not exit cleanly")
                check(DRAIN_SECONDS - 1 <= elapsed < DRAIN_SECONDS + 5,
                      "Server did not apply the documented HTTP drain deadline")
                check("HTTP drain deadline reached" in remaining,
                      "Forced request cancellation was not reported")
                assert_no_credentials(startup + remaining, password)
                passed.append("stalled request is cancelled after the 10-second HTTP drain deadline")
        finally:
            stop(process)
    for result in passed:
        print(f"PASS: {result}")
    print(f"HTTP/WebSocket lifecycle: {len(passed)} passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
