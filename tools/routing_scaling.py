"""Rust-only loopback routing A/B. Reuses benchmark.py's client, barriers and meters.

Each run has a fresh DB and process. Four devices per synthetic account, one
active account and fanout three. Idle accounts still receive control/heartbeats.
See docs/routing-performance.md for exact builds and recorded runs.
"""
import argparse
import csv
import ctypes
import hashlib
import json
import os
from pathlib import Path
import secrets
import signal
import statistics
import socket
import subprocess
import sys
import tempfile
import time

import benchmark as b
from runner_support import interrupted, stop_server


# Identical SDK layout/indices to codex/rust-profiling profile_server.py.
class UsageV4(ctypes.Structure):
    _fields_ = [("uuid", ctypes.c_uint8 * 16), ("values", ctypes.c_uint64 * 35)]


def hardware_counters(pid):
    info = UsageV4()
    lib = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    if lib.proc_pid_rusage(pid, 4, ctypes.byref(info)):
        raise OSError(ctypes.get_errno(), "proc_pid_rusage v4")
    return {"instructions": info.values[29], "cycles": info.values[30]}


class Meter(b.Meter):
    def sample(self):
        row = super().sample()
        for who, pid in (("server", self.server_pid), ("generator", os.getpid())):
            row.update({who + "_" + k: v for k, v in hardware_counters(pid).items()})
        return row

    def finish(self, first):
        result = super().finish(first)
        last = next(row for row in reversed(self.samples) if row["time"] <= first["time"] + result["wall_s"])
        rows = [r for r in self.samples if first["time"] <= r["time"] <= last["time"]]
        for who in ("server", "generator"):
            for metric in ("instructions", "cycles"):
                result[who + "_" + metric] = last[who + "_" + metric] - first[who + "_" + metric]
            result[who + "_footprint_median_bytes"] = statistics.median(r[who + "_footprint_bytes"] for r in rows)
            result[who + "_footprint_sampled_peak_bytes"] = max(r[who + "_footprint_bytes"] for r in rows)
        return result


def phase(group, meter, mode, size, rate, seconds, name):
    # benchmark.load sends targeted JSON/CCB1. Legacy uses the same driver and
    # oracle, suppressing only the optional target header at the client boundary.
    codec = "ccb1" if mode == "ccb1" else "json"
    sender = group.clients[0]
    original = sender.send
    if mode == "legacy":
        def send(command, headers, body):
            headers = {k: v for k, v in headers.items() if k != "x-clipcascade-recipients"}
            return original(command, headers, body)
        sender.send = send
    try:
        result, rows = b.load(group, meter, name, codec, "text", size, rate, seconds)
        result["mode"] = mode
        result["delivered_body_bytes"] = sum(row["body_bytes"] for row in rows)
        result["server_instructions_per_delivery"] = result["server_instructions"] / result["deliveries"]
        result["server_cpu_us_per_delivery"] = 1e6 * result["server_cpu_s"] / result["deliveries"]
        return result, rows
    finally:
        sender.send = original


def worker(spec):
    out = Path(spec["out"])
    meter = Meter(spec["server_pid"])
    groups, phases, deliveries = [], [], []
    admin = b.HttpClient(spec["base"])
    try:
        admin.login("admin", spec["password"])
        for user in range(spec["connections"] // 4):
            username = f"routing_{user}"
            reply = admin.request("POST", "/admin/register-user", json={"username": username,
                "password": b.digest(spec["password"]), "role": "USER", "enabled": True})
            assert reply.status_code == 200
            http = b.HttpClient(spec["base"]).login(username, spec["password"])
            http.close()
            groups.append(b.Group(http, 4))
        admin.close()
        # Includes periodic 20-second heartbeat/control traffic in real runs.
        start_controls = sum(g.controls for g in groups)
        first = meter.begin("idle")
        time.sleep(spec["idle"])
        idle = meter.finish(first)
        idle.update(connections=spec["connections"], control_messages=sum(g.controls for g in groups) - start_controls)
        phases.append(idle)
        for mode in ("legacy", "targeted_json", "ccb1"):
            for prefix, duration in (("warm", spec["warm"]), ("load", spec["seconds"])):
                controls = sum(g.controls for g in groups)
                result, rows = phase(groups[0], meter, mode, spec["payload"], spec["rate"], duration, f"{prefix}_{mode}")
                result["connections"] = spec["connections"]
                result["control_messages"] = sum(g.controls for g in groups) - controls
                # Error if any foreign account receives a clipboard frame.
                result["foreign_errors"] = [e for g in groups[1:] for e in g.errors]
                result["server_instructions_per_delivery_idle_adjusted"] = (result["server_instructions"] - idle["server_instructions"] / idle["wall_s"] * result["wall_s"]) / result["deliveries"]
                result["server_cpu_us_per_delivery_idle_adjusted"] = 1e6 * (result["server_cpu_s"] - idle["server_cpu_s"] / idle["wall_s"] * result["wall_s"]) / result["deliveries"]
                phases.append(result)
                deliveries.extend(rows)
                b.write_json(out / "phases.json", phases)
                assert result["missing"] == 0 and not result["errors"] and not result["foreign_errors"], result
                print(json.dumps({k: result[k] for k in ("phase", "connections", "server_cpu_us_per_delivery", "latency_p99_ms", "deliveries")}), flush=True)
        # A finite post-load observation catches late duplicate/foreign delivery.
        time.sleep(.6)
        assert not [e for g in groups for e in g.errors]
    finally:
        for g in groups:
            g.stop.set()
        for g in groups:
            g.close()
        admin.close()
        meter.stop.set()
        meter.thread.join()
        b.write_json(out / "phases.json", phases)
        for name, rows in (("resources", meter.samples), ("deliveries", deliveries)):
            if rows:
                with (out / f"{name}.csv").open("w") as f:
                    writer = csv.DictWriter(f, fieldnames=rows[0].keys())
                    writer.writeheader()
                    writer.writerows(rows)


def run(args, variant, level, repeat):
    out = args.output / f"{repeat}-{level}-{variant}"
    out.mkdir()
    binary = getattr(args, variant)
    meta = {"variant": variant, "connections": level, "repeat": repeat,
            "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
            "environment_before": b.environment()}
    with tempfile.TemporaryDirectory(prefix="cc-routing-") as tmp:
        runtime = Path(tmp)
        with socket.socket() as reserve:
            reserve.bind(("127.0.0.1", 0))
            port = reserve.getsockname()[1]
        password = secrets.token_urlsafe(32)
        secret = runtime / "password"
        secret.write_text(password)
        secret.chmod(0o600)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("CLIPCASCADE_", "CC_"))}
        env.update(CLIPCASCADE_BIND=f"127.0.0.1:{port}",
                   CLIPCASCADE_DATABASE_URL=f"sqlite://{runtime / 'server.sqlite'}",
                   CLIPCASCADE_BOOTSTRAP_USERNAME="admin", CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
                   CLIPCASCADE_MAX_MESSAGE_SIZE_MIB="1", CLIPCASCADE_COOKIE_SECURE="false")
        with (runtime / "server.log").open("w") as log:
            server = subprocess.Popen([str(binary)], cwd=runtime, env=env, stdout=log, stderr=subprocess.STDOUT)
            generator = None
            try:
                http = b.HttpClient(f"http://127.0.0.1:{port}")
                deadline = b.now() + 60
                while b.now() < deadline:
                    assert server.poll() is None, "Server exited before readiness"
                    try:
                        response = http.session.get(http.base_url + "/health", timeout=.2)
                        if response.status_code == 200 and response.text == "OK":
                            break
                    except Exception:
                        pass
                    time.sleep(.02)
                else:
                    raise TimeoutError("Readiness deadline")
                http.close()
                spec = {"out": str(out), "server_pid": server.pid, "base": http.base_url,
                        "password": password, "connections": level, "idle": args.idle,
                        "warm": args.warm, "seconds": args.seconds, "rate": args.rate, "payload": args.payload}
                private = runtime / "worker.json"
                private.write_text(json.dumps(spec))
                private.chmod(0o600)
                generator = subprocess.Popen([sys.executable, str(Path(__file__).resolve()), "--worker", str(private)], env=env)
                meta["generator_exit_code"] = generator.wait(timeout=300)
                assert meta["generator_exit_code"] == 0
            finally:
                if generator is not None and generator.poll() is None:
                    stop_server(generator, expected_exit_codes=(0, -signal.SIGTERM))
                meta.update(stop_server(server, expected_exit_codes=(0, 128 + signal.SIGTERM)))
                meta["environment_after"] = b.environment()
                b.write_json(out / "run.json", meta)
            assert meta["shutdown_clean"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path)
    parser.add_argument("--a", type=Path)
    parser.add_argument("--b", type=Path)
    parser.add_argument("--a-commit")
    parser.add_argument("--b-commit")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--levels", type=int, nargs="+", default=[4, 64, 256])
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--idle", type=float, default=22)
    parser.add_argument("--warm", type=float, default=2)
    parser.add_argument("--seconds", type=float, default=6)
    parser.add_argument("--rate", type=float, default=100)
    parser.add_argument("--payload", type=int, default=256)
    args = parser.parse_args()
    signal.signal(signal.SIGTERM, interrupted)
    if args.worker:
        worker(json.loads(args.worker.read_text()))
        return
    import wsaccel.utf8validator  # Preserve real UTF-8 validation at benchmark speed.
    if not all((args.a, args.b, args.a_commit, args.b_commit, args.output)):
        parser.error("Require both binaries, commits and output")
    if not 1 <= args.repeats <= 5 or any(n % 4 or not 4 <= n <= 512 for n in args.levels):
        parser.error("Require 1..5 repeats and 4..512 connections in groups of four")
    args.a, args.b, args.output = (p.resolve() for p in (args.a, args.b, args.output))
    args.output.mkdir(parents=True, exist_ok=False)
    b.write_json(args.output / "identity.json", {
        "commits": {"a": args.a_commit, "b": args.b_commit},
        "sha256": {v: hashlib.sha256(getattr(args, v).read_bytes()).hexdigest() for v in ("a", "b")},
        "runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "shared_runner_sha256": hashlib.sha256(Path(b.__file__).read_bytes()).hexdigest(),
        "client_sha256": hashlib.sha256((b.ROOT / "tests/support/client.py").read_bytes()).hexdigest(),
        "cargo_lock_sha256": hashlib.sha256((b.ROOT / "Cargo.lock").read_bytes()).hexdigest(),
        "rustc": b.command(["rustc", "-vV"]), "python": sys.version,
        "dependencies": b.command([sys.executable, "-m", "pip", "freeze"]),
        "environment": b.environment(), "levels": args.levels, "repeats": args.repeats,
        "settings": {k: getattr(args, k) for k in ("idle", "warm", "seconds", "rate", "payload")},
        "build_command": "cargo build --release --workspace --locked --offline",
        "RUSTFLAGS": os.environ.get("RUSTFLAGS", ""), "timestamp_unix": time.time()})
    for repeat in range(1, args.repeats + 1):
        for level in args.levels:
            for variant in (("a", "b") if repeat % 2 else ("b", "a")):
                print(f"Run {repeat} level={level} variant={variant}", flush=True)
                run(args, variant, level, repeat)
                time.sleep(5)


if __name__ == "__main__":
    main()
