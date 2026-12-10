"""Reusable disposable process lifetime: stable endpoint/data, replaceable process.

Setup/profile differences live here, never in shared black-box assertions.
"""
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import subprocess
import tempfile
import time

import requests

from runner_support import stop_server


class RestartServer:
    def __init__(self, kind, executable, reports, *, persistent=True, ttl=3600, java_write_delay_ms=0, lockout=None, trusted_proxy=False, p2p=False, lifecycle=None):
        if kind not in ("rust", "java"):
            raise ValueError(f"Unsupported server: {kind}")
        self.lifecycle = lifecycle
        self.lockout = lockout
        self.trusted_proxy = trusted_proxy
        self.p2p = p2p
        self.java_write_delay_ms = java_write_delay_ms
        self.kind = kind
        self.executable = executable
        self.reports = Path(reports)
        self.reports.mkdir(parents=True)
        self.runtime = tempfile.TemporaryDirectory(prefix="clipcascade-restart-")
        self.directory = Path(self.runtime.name)
        self.persistent = persistent
        self.ttl = ttl
        self.process = None
        self.log = None
        self.events = []
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            self.port = reservation.getsockname()[1]
        self.base_url = f"http://127.0.0.1:{self.port}"
        self.admin_password = secrets.token_urlsafe(32) if kind == "rust" else "admin123"
        self.secret = self.directory / "bootstrap-password"
        with os.fdopen(os.open(self.secret, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as file:
            file.write(self.admin_password)
        try:
            self.start()
        except BaseException:
            self.close()
            raise

    def save_metadata(self):
        (self.reports / "lifecycle.json").write_text(json.dumps({
            "base_url": self.base_url, "events": self.events,
        }, indent=2) + "\n")

    def start(self):
        if self.process is not None:
            raise RuntimeError("Stop the current process before starting a replacement")
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(("CLIPCASCADE_", "CC_", "SPRING_", "SERVER_", "APP_"))
               and key not in ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS")}
        enabled = str(self.persistent).lower()
        if self.kind == "rust":
            env.update(CLIPCASCADE_BIND=f"127.0.0.1:{self.port}",
                       CLIPCASCADE_DATABASE_URL=f"sqlite://{self.directory / 'server.sqlite'}",
                       CLIPCASCADE_BOOTSTRAP_USERNAME="admin",
                       CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(self.secret),
                       CLIPCASCADE_COOKIE_SECURE="false", CLIPCASCADE_MAX_MESSAGE_SIZE_MIB="1",
                       CLIPCASCADE_SESSION_PERSISTENCE_ENABLED=enabled,
                       CLIPCASCADE_SESSION_TTL_SECONDS=str(self.ttl))
            command = [str(self.executable)]
        else:
            env.update(CC_PORT=str(self.port), CC_P2P_ENABLED="false", CC_SIGNUP_ENABLED="false",
                       CC_DONATIONS_ENABLED="false", CC_SESSION_PERSISTENCE_ENABLED=enabled,
                       CC_EXTERNAL_BROKER_ENABLED="false", CC_BFA_CACHE_ENABLED="false",
                       CC_MAX_MESSAGE_SIZE_IN_MiB="1", CC_SESSION_TIMEOUT=f"{self.ttl}s",
                       CC_SERVER_DB_URL="jdbc:h2:file:./database/clipcascade;CIPHER=AES;MODE=PostgreSQL;"
                                        f"WRITE_DELAY={self.java_write_delay_ms}")
            command = ["java", "-jar", str(self.executable), "--server.address=127.0.0.1"]
        if self.lockout is not None:
            prefix = "CLIPCASCADE_" if self.kind == "rust" else "CC_"
            env.update({prefix + key: str(value) for key, value in self.lockout.items()})
            if self.kind == "rust" and self.trusted_proxy:
                env["CLIPCASCADE_TRUSTED_PROXIES"] = "127.0.0.1"
        if self.lifecycle is not None:
            prefix = "CLIPCASCADE_" if self.kind == "rust" else "CC_"
            env.update({prefix + key: str(value) for key, value in self.lifecycle.items()})
        if self.p2p:
            from tests.support.p2p_fixtures import STUN, ORIGIN
            prefix = "CLIPCASCADE_" if self.kind == "rust" else "CC_"
            env.update({prefix + "P2P_ENABLED": "true", prefix + "P2P_STUN_URL": STUN,
                        prefix + "ALLOWED_ORIGINS": ORIGIN})
        generation = len([event for event in self.events if event["action"] == "start"])
        self.log = (self.reports / f"server-{generation}.log").open("w")
        try:
            self.process = subprocess.Popen(command, cwd=self.directory, env=env,
                                            stdout=self.log, stderr=subprocess.STDOUT)
        except BaseException:
            self.log.close()
            self.log = None
            raise
        self.events.append({"action": "start", "generation": generation,
                            "profile": ("p2p" if self.p2p else "p2s") + ("-durable-sessions" if self.persistent else "-memory-sessions"),
                            "ttl_seconds": self.ttl,
                            "lockout_settings": self.lockout,
                            "account_lifecycle_settings": self.lifecycle,
                            "trusted_loopback_proxy": self.trusted_proxy,
                            "storage_settings": {"sqlite_synchronous": "FULL"} if self.kind == "rust"
                                else {"h2_write_delay_ms": self.java_write_delay_ms}})
        self.save_metadata()
        with requests.Session() as health:
            health.trust_env = False
            deadline = time.monotonic() + 90
            while True:
                if self.process.poll() is not None:
                    raise RuntimeError(f"Server exited during startup: {self.reports}")
                try:
                    response = health.get(self.base_url + "/health", timeout=1)
                    if response.status_code == 200 and response.text == "OK":
                        break
                except requests.RequestException:
                    pass
                if time.monotonic() >= deadline:
                    raise TimeoutError(f"Server startup timed out: {self.reports}")
                time.sleep(0.1)  # readiness polling, never a race-order assertion

    def stop(self, *, crash=False):
        if self.process is None:
            return
        process, self.process = self.process, None
        if crash:
            running = process.poll() is None
            if running:
                process.kill()
            process.wait(timeout=15)
            result = {"intentional_crash": True, "server_exit_code": process.returncode,
                      "expected_termination": running and process.returncode == -signal.SIGKILL}
        else:
            codes = (0,) if self.kind == "rust" else (0, 128 + signal.SIGTERM)
            result = stop_server(process, expected_exit_codes=codes)
            result["expected_termination"] = result["shutdown_clean"]
        self.log.close()
        self.log = None
        self.events.append({"action": "stop", **result})
        self.save_metadata()
        if not result["expected_termination"]:
            raise RuntimeError(f"Unexpected server termination: {result}; see {self.reports}")

    def restart(self, *, crash=False, persistent=None):
        self.stop(crash=crash)
        if persistent is not None:
            self.persistent = persistent
        self.start()

    def close(self):
        try:
            self.stop()
        finally:
            self.runtime.cleanup()
