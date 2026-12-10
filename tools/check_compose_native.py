"""Native fallback for proxy/TLS checks when Docker is unavailable.

This does NOT test images, Compose, mounts, Linux permissions or public ACME.
The CA is private to the test and is never installed into the host trust store.
"""

import argparse
import json
import os
import secrets
import signal
import sqlite3
import sys
import subprocess
import tempfile
import time
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from contextlib import closing
from check_compose import client, delivery, port, tls_ready, ROOT
from runner_support import stop_server


def check_edge_headers(backend_port, url, ca):
    observed = {}

    class Capture(BaseHTTPRequestHandler):
        def do_GET(self):
            observed.update({k.lower(): v for k, v in self.headers.items()})
            self.send_response(200)
            self.end_headers()

        def log_message(self, *args):
            pass

    with HTTPServer(("127.0.0.1", backend_port), Capture) as capture:
        thread = threading.Thread(target=capture.serve_forever, daemon=True)
        thread.start()
        try:
            with closing(client(url, ca)) as probe:
                response = probe.request(
                    "GET",
                    "/edge-check",
                    headers={
                        "Origin": url,
                        "Forwarded": "for=203.0.113.99;proto=http",
                        "X-Forwarded-For": "203.0.113.99",
                        "X-Forwarded-Host": "evil.invalid",
                        "X-Forwarded-Proto": "http",
                        "X-Forwarded-Port": "1",
                        "X-Forwarded-Prefix": "/evil",
                    },
                )
                assert response.status_code == 200
            host = url.removeprefix("https://")
            assert observed["host"] == observed["x-forwarded-host"] == host
            assert observed["origin"] == url
            assert observed["x-forwarded-proto"] == "https"
            assert observed["x-forwarded-for"] in ("127.0.0.1", "::1")
            assert (
                not {"forwarded", "x-forwarded-port", "x-forwarded-prefix"}
                & observed.keys()
            )
        finally:
            capture.shutdown()
            thread.join(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--caddy", type=Path, required=True, help="Local Caddy executable"
    )
    args = parser.parse_args()
    (ROOT / "reports").mkdir(exist_ok=True)
    report_path = ROOT / "reports/compose-native-proxy.json"
    report_path.unlink(missing_ok=True)

    results = []
    for durable in (False, True):
        with tempfile.TemporaryDirectory(prefix="cc-native-proxy-") as directory:
            temp = Path(directory)
            backend_port, tls_port = port(), port()
            url = f"https://localhost:{tls_port}"
            password = secrets.token_urlsafe(32)
            secret = temp / "password"
            secret.write_text(password)
            secret.chmod(0o600)
            env = dict(
                os.environ,
                CLIPCASCADE_BIND=f"127.0.0.1:{backend_port}",
                CLIPCASCADE_DATABASE_URL=f"sqlite://{temp}/db.sqlite",
                CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
                CLIPCASCADE_COOKIE_SECURE="true",
                CLIPCASCADE_ALLOWED_ORIGINS=url,
                CLIPCASCADE_SESSION_PERSISTENCE_ENABLED=str(durable).lower(),
                XDG_DATA_HOME=str(temp / "caddy-data"),
                XDG_CONFIG_HOME=str(temp / "caddy-config"),
            )
            cfg = (ROOT / "deploy/compose/caddy/Caddyfile").read_text()
            cfg = cfg.replace(
                "{$DOMAIN} {", f"{url} {{\n tls internal\n bind 127.0.0.1"
            )
            cfg = cfg.replace("clipcascade:8080", f"127.0.0.1:{backend_port}")
            cfg = (
                "{\n admin off\n auto_https disable_redirects\n skip_install_trust\n}\n"
                + cfg
            )
            (temp / "Caddyfile").write_text(cfg)
            logs = (ROOT / f"reports/native-proxy-{durable}.log").open("w")
            server = None
            proxy = None
            try:
                server = subprocess.Popen(
                    [str(ROOT / "target/debug/clipcascade-rs")],
                    env=env,
                    stdout=logs,
                    stderr=logs,
                )
                proxy = subprocess.Popen(
                    [
                        str(args.caddy.resolve()),
                        "run",
                        "--config",
                        str(temp / "Caddyfile"),
                        "--adapter",
                        "caddyfile",
                    ],
                    env=env,
                    stdout=logs,
                    stderr=logs,
                )
                ca = temp / "caddy-data/caddy/pki/authorities/local/root.crt"
                end = time.monotonic() + 30
                while not ca.exists():
                    assert server.poll() is None and proxy.poll() is None
                    assert time.monotonic() < end
                    time.sleep(0.1)
                tls_ready(url, ca)
                os.environ["WEBSOCKET_CLIENT_CA_BUNDLE"] = str(ca)
                with closing(client(url, ca)) as http:
                    http.login("admin", password)
                    assert http.request("GET", "/validate-session").text == "OK"
                    assert all(
                        c.secure and c.has_nonstandard_attr("HttpOnly")
                        for c in http.session.cookies
                    )
                    delivery(http, password, ca)
                    server.terminate()
                    server.wait(timeout=30)
                    assert server.returncode == 0
                    secret.write_text(secrets.token_urlsafe(32))
                    server = subprocess.Popen(
                        [str(ROOT / "target/debug/clipcascade-rs")],
                        env=env,
                        stdout=logs,
                        stderr=logs,
                    )
                    tls_ready(url, ca)
                    assert http.request("GET", "/whoami").status_code == (
                        200 if durable else 302
                    )
                    http.login("admin", password)
                    delivery(http, password, ca)
                    server.terminate()
                    server.wait(timeout=30)
                    assert server.returncode == 0
                    with closing(sqlite3.connect(temp / "db.sqlite")) as db:
                        assert db.execute("PRAGMA integrity_check").fetchone() == (
                            "ok",
                        )
                    check_edge_headers(backend_port, url, ca)
                results.append(
                    {
                        "durable": durable,
                        "tls_validation": True,
                        "untrusted_ca_rejected": True,
                        "native_login_session_bidirectional_stomp": True,
                        "secure_httponly_cookie": True,
                        "edge_headers_captured_and_spoofing_rejected": True,
                        "sigterm_exit": 0,
                        "bootstrap_not_reset": True,
                        "integrity_check": "ok",
                    }
                )
            finally:
                cleanup_failed = False
                for process in (server, proxy):
                    if process and process.poll() is None:
                        outcome = stop_server(
                            process, expected_exit_codes={0}, timeout=30
                        )
                        cleanup_failed |= not outcome["shutdown_clean"]
                logs.close()
                os.environ.pop("WEBSOCKET_CLIENT_CA_BUNDLE", None)
                if cleanup_failed:
                    raise RuntimeError(
                        "A native test process required unclean shutdown"
                    )
    report_path.write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda signum, frame: sys.exit(128 + signum))
    main()
