"""Bounded macOS loopback Java/Rust relay benchmark; see docs/performance.md.

Uses the shared black-box client, never server internals. No clipboard or crypto.
Server and generator are separate processes. Temporary credentials/DB/logs die
with the disposable runtime; only counters and synthetic delivery IDs survive.
"""
import argparse
import base64
import csv
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import signal
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tests.support.client import HttpClient, StompClient, digest
from reference import load_reference, verify_artifact
from runner_support import interrupted, stop_server


def now():
    """System-wide monotonic seconds, also on macOS Python 3.9."""
    return time.clock_gettime(time.CLOCK_MONOTONIC)


class Usage(ctypes.Structure):
    # macOS SDK sys/resource.h: rusage_info_v0. CPU counters are Mach ticks,
    # NOT nanoseconds on Apple Silicon; check against getrusage in harness.
    _fields_ = [("uuid", ctypes.c_uint8 * 16)] + [
        (n, ctypes.c_uint64) for n in
        ("user", "system", "idle", "interrupt", "pageins", "wired", "rss",
         "footprint", "start", "exit")]


class Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


def usage(pid):
    lib = ctypes.CDLL("/usr/lib/libproc.dylib", use_errno=True)
    data, clock = Usage(), Timebase()
    if lib.proc_pid_rusage(pid, 0, ctypes.byref(data)):
        raise OSError(ctypes.get_errno(), "proc_pid_rusage")
    ctypes.CDLL(None).mach_timebase_info(ctypes.byref(clock))
    return {"cpu_s": (data.user + data.system) * clock.numer / clock.denom / 1e9,
            "rss_bytes": data.rss, "footprint_bytes": data.footprint}


def quantile(values, p):
    """Nearest-rank, including tails; no interpolated invented observations."""
    return sorted(values)[max(0, math.ceil(len(values) * p) - 1)] if values else None


class Meter:
    def __init__(self, server_pid):
        self.server_pid = server_pid
        self.phase = "setup"
        self.samples = []
        self.errors = []
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self.loop, daemon=True)
        self.thread.start()

    def sample(self):
        row = {"time": now(), "phase": self.phase}
        for name, pid in (("server", self.server_pid), ("generator", os.getpid())):
            row.update({name + "_" + k: v for k, v in usage(pid).items()})
        self.samples.append(row)
        return row

    def loop(self):
        while not self.stop.wait(.2):
            try:
                self.sample()
            except Exception as error:
                self.errors.append(type(error).__name__)
                return

    def begin(self, phase):
        self.phase = phase
        return self.sample()

    def finish(self, first):
        assert not self.errors, self.errors
        last = self.sample()
        rows = [r for r in self.samples if first["time"] <= r["time"] <= last["time"]]
        result = {"phase": first["phase"], "wall_s": last["time"] - first["time"]}
        for who in ("server", "generator"):
            cpu = last[who + "_cpu_s"] - first[who + "_cpu_s"]
            result[who + "_cpu_s"] = cpu
            result[who + "_cpu_pct_one_core"] = 100 * cpu / result["wall_s"]
            result[who + "_rss_median_bytes"] = statistics.median(r[who + "_rss_bytes"] for r in rows)
            result[who + "_rss_sampled_peak_bytes"] = max(r[who + "_rss_bytes"] for r in rows)
        self.phase = "between"
        return result


class Payload:
    def __init__(self, codec, kind, size, phase):
        self.codec, self.kind, self.size, self.phase = codec, kind, size, phase
        self.data = (bytes(range(256)) * (size // 256 + 1))[:size]
        self.text = base64.b64encode(self.data).decode("ascii")

    def header(self, seq):
        return {"type": self.kind, **({"encrypted": True} if self.codec == "ccb1" else {}),
                "metadata": {"contentSizeBytes": self.size, "benchmarkPhase": self.phase,
                             "benchmarkSeq": seq}}

    def body(self, seq):
        obj = self.header(seq)
        if self.codec == "json":
            return json.dumps({**obj, "payload": self.text}, separators=(",", ":")).encode()
        header = json.dumps(obj, separators=(",", ":")).encode()
        return b"CCB1" + struct.pack(">I", len(header)) + header + self.data

    def validate(self, body):
        if self.codec == "json":
            obj = json.loads(body)
            seq = obj["metadata"]["benchmarkSeq"]
            assert obj == {**self.header(seq), "payload": self.text}, "JSON content mismatch"
        else:
            assert body[:4] == b"CCB1"
            length = struct.unpack(">I", body[4:8])[0]
            obj = json.loads(body[8:8 + length])
            seq = obj["metadata"]["benchmarkSeq"]
            assert body == self.body(seq), "CCB1 byte mismatch"
        return seq


class Group:
    def __init__(self, http, count):
        self.clients, self.ids, self.threads = [], [], []
        self.stop = threading.Event()
        self.errors, self.rows, self.seen = [], [], set()
        self.expected, self.payload = {}, None
        self.controls = 0
        try:
            known = set()
            for i in range(count):
                c = StompClient(http, {"x-clipcascade-binary": "ccb1",
                    "x-clipcascade-recipient-updates": "1",
                    "x-clipcascade-no-self-echo": "true", "heart-beat": "20000,20000"})
                self.clients.append(c)
                c.subscribe(updates=False)
                while True:
                    frame = c.receive()
                    obj = json.loads(frame.body)
                    assert obj.get("_cc_control") == "relay-recipients"
                    ids = {r["id"] for r in obj["recipients"]}
                    if len(ids) == i + 1:
                        break
                new = ids - known
                assert len(new) == 1
                self.ids.append(new.pop())
                known = ids
            # Drain membership churn before any idle/load measurement. Every
            # subscriber must observe the final group, not just the last joiner.
            for c in self.clients[:-1]:
                while True:
                    obj = json.loads(c.receive().body)
                    assert obj.get("_cc_control") == "relay-recipients"
                    if {r["id"] for r in obj["recipients"]} == known:
                        break
            for i, c in enumerate(self.clients):
                thread = threading.Thread(target=self.read, args=(i, c), daemon=True)
                thread.start()
                self.threads.append(thread)
            heartbeat = threading.Thread(target=self.heartbeat, daemon=True)
            heartbeat.start()
            self.threads.append(heartbeat)
        except BaseException:
            self.close()
            raise

    def heartbeat(self):
        while not self.stop.wait(20):
            try:
                for c in self.clients:
                    c.ws.send_binary(b"\n")
            except Exception as error:
                if not self.stop.is_set():
                    self.errors.append(type(error).__name__)

    def read(self, recipient, client):
        while not self.stop.is_set():
            try:
                frame = client.receive(timeout=.5)
                arrived = now()
                assert frame.command == "MESSAGE", "Unexpected command"
                if frame.body.startswith(b"{"):
                    control = json.loads(frame.body)
                    if control.get("_cc_control") == "relay-recipients":
                        self.controls += 1
                        continue
                assert self.payload is not None, "Unsolicited clipboard delivery"
                seq = self.payload.validate(frame.body)
                due, sent = self.expected[seq]
                key = (recipient, seq)
                assert recipient in (1, 2, 3)[:len(self.clients) - 1], "Wrong recipient"
                assert key not in self.seen, "Duplicate delivery"
                self.seen.add(key)
                self.rows.append({"phase": self.payload.phase, "recipient": recipient,
                                  "seq": seq, "due": due, "sent": sent, "arrived": arrived,
                                  "body_bytes": len(frame.body)})
            except TimeoutError:
                continue
            except Exception as error:
                if not self.stop.is_set():
                    self.errors.append(type(error).__name__ + ": " + str(error)[:100])
                return

    def close(self):
        self.stop.set()
        for thread in self.threads:
            thread.join(timeout=2)
        for c in self.clients:
            c.close()


def load(group, meter, name, codec, kind, size, rate, seconds):
    assert not group.errors, group.errors
    group.payload = Payload(codec, kind, size, name)
    group.expected, group.rows, group.seen = {}, [], set()
    targets = ",".join(group.ids[1:4])
    headers = {"destination": "/app/cliptext" if codec == "json" else "/app/clipbinary",
               "content-type": "application/json" if codec == "json" else "application/octet-stream",
               "x-clipcascade-recipients": targets}
    count, fanout = round(rate * seconds), min(3, len(group.clients) - 1)
    first = meter.begin(name)
    origin = now()
    send_lags = []
    for seq in range(count):
        due = origin + seq / rate
        body = group.payload.body(seq)
        time.sleep(max(0, due - now()))
        sent = now()
        send_lags.append(sent - due)
        group.expected[seq] = (due, sent)
        group.clients[0].send("SEND", headers, body)
        if group.errors:
            break
        if sent - due > 2:
            group.errors.append("Generator more than 2 seconds behind schedule")
            break
    deadline = now() + 10
    while len(group.rows) < count * fanout and not group.errors and now() < deadline:
        time.sleep(.002)
    time.sleep(max(0, origin + seconds - now()))
    result = meter.finish(first)
    result.update(codec=codec, kind=kind, payload_bytes=size, connections=len(group.clients),
                  fanout=fanout, requested_publish_s=rate, requested_seconds=seconds,
                  attempted=len(group.expected), deliveries=len(group.rows),
                  missing=count * fanout - len(group.rows), errors=list(group.errors),
                  generator_send_lag_p99_ms=1000 * quantile(send_lags, .99),
                  generator_send_lag_max_ms=1000 * max(send_lags))
    result["deliveries_s"] = len(group.rows) / result["wall_s"]
    result["payload_bytes_s"] = size * len(group.rows) / result["wall_s"]
    result["body_bytes_s"] = sum(r["body_bytes"] for r in group.rows) / result["wall_s"]
    for metric, start in (("latency", "sent"), ("scheduled_latency", "due")):
        for p in (50, 95, 99):
            q = quantile([r["arrived"] - r[start] for r in group.rows], p / 100)
            result[f"{metric}_p{p}_ms"] = q * 1000 if q is not None else None
    rows = list(group.rows)
    # Keep the previous oracle active between phases: late duplicates must fail.
    return result, rows


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def worker(spec):
    out = Path(spec["out"])
    meter = Meter(spec["server_pid"])
    results, deliveries, group = [], [], None
    http = HttpClient(spec["base"])
    def record(result, rows=()):
        results.append(result)
        deliveries.extend(rows)
        write_json(out / "phases.json", results)
        print(json.dumps({k: result[k] for k in ("phase", "wall_s", "server_cpu_pct_one_core",
                         "server_rss_median_bytes", "deliveries", "errors") if k in result}), flush=True)
    def idle(name, seconds):
        first = meter.begin(name)
        controls = group.controls if group else 0
        time.sleep(seconds)
        r = meter.finish(first)
        r.update(connections=len(group.clients) if group else 0,
                 control_messages=(group.controls - controls) if group else 0)
        if group:
            assert not group.errors, group.errors
        record(r)
    pilot = spec["pilot"]
    try:
        http.login("admin", spec["password"])
        # An ordinary synthetic account keeps the measured workload non-admin.
        response = http.request("POST", "/admin/register-user", json={"username": "bench_user",
                    "password": digest(spec["password"]), "role": "USER", "enabled": True})
        assert response.status_code == 200
        http.close()
        http = HttpClient(spec["base"]).login("bench_user", spec["password"])
        http.close()  # Retain cookies, but leave no idle HTTP keep-alive socket.
        group = Group(http, 2)
        r, rows = load(group, meter, "first_delivery", "json", "text", 256, 1, 1)
        if r["missing"] or r["errors"]:
            record(r, rows)
        assert r["missing"] == 0 and not r["errors"], r
        r["process_to_first_delivery_s"] = rows[0]["arrived"] - spec["process_start"]
        r["health_to_first_delivery_s"] = rows[0]["arrived"] - spec["ready"]
        record(r, rows)
        group.close()
        group = Group(http, 4)
        cases = [("text", 256, 200), ("image", 65536, 40), ("files", 921600, 12)]
        for codec in ("json", "ccb1"):
            for kind, size, rate in cases:
                r, rows = load(group, meter, f"warm_{codec}_{kind}", codec, kind, size,
                               rate, 1 if pilot else 6)
                record(r, rows)
                assert not r["missing"] and not r["errors"], r
        group.close()
        group = None
        idle("idle_0", 2 if pilot else 22)
        group = Group(http, 4)
        idle("idle_4", 2 if pilot else 22)
        for codec in ("json", "ccb1"):
            for kind, size, rate in cases:
                seconds = 2 if pilot else (30 if kind == "files" else 12)
                r, rows = load(group, meter, f"fixed_{codec}_{kind}", codec, kind, size, rate, seconds)
                record(r, rows)
                assert not r["missing"] and not r["errors"], r
        group.close()
        group = Group(http, 32)
        idle("idle_32", 2 if pilot else 22)
        for rate in (200, 800, 2000):
            r, rows = load(group, meter, f"step_{rate}", "ccb1", "text", 256, rate, 2 if pilot else 6)
            record(r, rows)
            if r["missing"] or r["errors"] or r["generator_send_lag_p99_ms"] > 100:
                break
        assert not group.errors, group.errors
        group.close()
        group = None
        for i in range(3):
            idle(f"recovery_{i}", 2 if pilot else 10)
    finally:
        if group:
            group.close()
        http.close()
        meter.stop.set()
        meter.thread.join()
        write_json(out / "phases.json", results)
        for name, rows in (("resources", meter.samples), ("deliveries", deliveries)):
            if rows:
                with (out / f"{name}.csv").open("w") as f:
                    writer = csv.DictWriter(f, fieldnames=rows[0].keys())
                    writer.writeheader()
                    writer.writerows(rows)


def command(args):
    p = subprocess.run(args, capture_output=True, text=True)
    return (p.stdout + p.stderr).strip()


def environment():
    return {"platform": platform.platform(), "architecture": platform.machine(),
            "logical_cpus": os.cpu_count(), "loadavg": os.getloadavg(),
            "hardware": command(["sysctl", "hw.model", "hw.memsize", "hw.physicalcpu", "hw.logicalcpu"]),
            "power": command(["pmset", "-g", "batt"]), "thermal": command(["pmset", "-g", "therm"])}


def run(args, impl, repeat):
    out = args.output / f"{repeat}-{impl}"
    out.mkdir()
    meta = {"implementation": impl, "repeat": repeat, "environment_before": environment()}
    with tempfile.TemporaryDirectory(prefix="cc-benchmark-") as temp:
        runtime = Path(temp)
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        env = {k: v for k, v in os.environ.items() if not k.startswith(
            ("CC_", "CLIPCASCADE_", "SPRING_", "SERVER_", "APP_")) and k not in
            ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS")}
        # Java's pinned artifact has a fixed default bootstrap. Private loopback DB.
        password = "admin123"
        if impl == "java":
            env.update(CC_PORT=str(port), CC_P2P_ENABLED="false", CC_SIGNUP_ENABLED="false",
                       CC_DONATIONS_ENABLED="false", CC_SESSION_PERSISTENCE_ENABLED="false",
                       CC_EXTERNAL_BROKER_ENABLED="false", CC_BFA_CACHE_ENABLED="false",
                       CC_MAX_MESSAGE_SIZE_IN_MiB="1")
            cmd = ["java", "-jar", str(args.jar), "--server.address=127.0.0.1"]
        else:
            secret = runtime / "password"
            secret.write_text(password)
            secret.chmod(0o600)
            env.update(CLIPCASCADE_BIND=f"127.0.0.1:{port}",
                       CLIPCASCADE_DATABASE_URL=f"sqlite://{runtime / 'server.sqlite'}",
                       CLIPCASCADE_BOOTSTRAP_USERNAME="admin",
                       CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
                       CLIPCASCADE_MAX_MESSAGE_SIZE_MIB="1", CLIPCASCADE_COOKIE_SECURE="false")
            cmd = [str(args.binary)]
        meta["settings"] = {k: v for k, v in env.items() if k.startswith(("CC_", "CLIPCASCADE_"))
                            and "PASSWORD" not in k and "DATABASE" not in k}
        with (runtime / "server.log").open("w") as log:
            started = now()
            server = subprocess.Popen(cmd, cwd=runtime, env=env, stdout=log, stderr=subprocess.STDOUT)
            gen = None
            try:
                health = HttpClient(f"http://127.0.0.1:{port}")
                deadline = started + 90
                while now() < deadline:
                    assert server.poll() is None, "Server exited before health"
                    try:
                        response = health.session.get(health.base_url + "/health", timeout=.2)
                        if response.status_code == 200 and response.text == "OK":
                            break
                    except Exception:
                        pass
                    time.sleep(.02)
                else:
                    raise TimeoutError("Health readiness deadline")
                ready = now()
                meta["health_s"] = ready - started
                meta["ready_usage"] = usage(server.pid)
                spec = {"out": str(out), "server_pid": server.pid, "base": health.base_url,
                        "password": password, "pilot": args.pilot, "process_start": started, "ready": ready}
                private = runtime / "worker.json"
                private.write_text(json.dumps(spec))
                private.chmod(0o600)
                health.close()
                gen = subprocess.Popen([sys.executable, str(Path(__file__).resolve()), "--worker", str(private)], env=env)
                code = gen.wait(timeout=600)
                meta["generator_exit_code"] = code
                assert code == 0, f"Generator failed: {code}"
            finally:
                if gen is not None and gen.poll() is None:
                    stop_server(gen, expected_exit_codes=(0, -signal.SIGTERM))
                meta["final_usage"] = usage(server.pid) if server.poll() is None else None
                meta.update(stop_server(server, expected_exit_codes=(0, 128 + signal.SIGTERM)))
                meta["stdout_log_bytes"] = (runtime / "server.log").stat().st_size
                meta["file_log_bytes"] = sum(p.stat().st_size for p in runtime.rglob("*.log")
                                             if p.name != "server.log")
                meta["environment_after"] = environment()
                write_json(out / "run.json", meta)
            assert meta["shutdown_clean"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("--jar", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--pilot", action="store_true")
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    signal.signal(signal.SIGTERM, interrupted)
    if args.worker:
        worker(json.loads(args.worker.read_text()))
        return
    if platform.system() != "Darwin":
        parser.error("This resource collector currently supports macOS only")
    # Preserve the websocket library's real UTF-8 validation at load-test speed.
    import wsaccel.utf8validator
    if not all((args.jar, args.binary, args.output)) or not 1 <= args.repeats <= 5:
        parser.error("Require --jar, --binary, --output and 1..5 repeats")
    args.jar, args.binary, args.output = (p.resolve() for p in (args.jar, args.binary, args.output))
    args.output.mkdir(parents=True, exist_ok=False)
    ref = load_reference()
    verify_artifact(args.jar, ref)
    write_json(args.output / "identity.json", {"reference": ref, "jar_sha256": hashlib.sha256(args.jar.read_bytes()).hexdigest(),
        "rust_binary_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest(),
        "cargo_lock_sha256": hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest(),
        "runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "source_commit": command(["git", "-C", str(ROOT), "rev-parse", "HEAD"]),
        "server_tree": command(["git", "-C", str(ROOT), "rev-parse", "HEAD:server"]),
        "server_diff": command(["git", "-C", str(ROOT), "diff", "HEAD", "--", "server", "Cargo.lock", "Cargo.toml"]),
        "java": command(["java", "-version"]), "java_defaults": command(["java", "-XX:+PrintCommandLineFlags", "-version"]),
        "rustc": command(["rustc", "-vV"]), "python": sys.version,
        "dependencies": command([sys.executable, "-m", "pip", "freeze"]),
        "environment": environment(), "pilot": args.pilot, "repeats": args.repeats,
        "build_command": "cargo build --release --workspace --locked --offline",
        "RUSTFLAGS": os.environ.get("RUSTFLAGS", ""), "timestamp_unix": time.time()})
    for repeat in range(1, args.repeats + 1):
        for impl in (("java", "rust") if repeat % 2 else ("rust", "java")):
            print(f"Run {repeat} {impl}", flush=True)
            run(args, impl, repeat)
            time.sleep(3 if args.pilot else 15)


if __name__ == "__main__":
    main()
