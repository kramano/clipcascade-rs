"""Bounded stock Linux release-package smoke with two real, isolated X11 clipboards.

No client modules are imported or patched. Docker exec drives the stock CLI stdin.
Private profiles and packet captures live only in disposable containers/runtime.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import select
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import tarfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from tests.support.client import HttpClient, digest
from tools.run_reference_p2p import wait_ready
from tools.runner_support import interrupted, stop_server
from tools.reference import load_reference, verify_artifact


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def wait_for(check, timeout=30):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(.2)
    raise TimeoutError("Bounded observation did not complete")


@contextmanager
def suspended(process):
    """Acknowledge this owned child's stopped state before creating new fixtures."""
    try:
        process.send_signal(signal.SIGSTOP)

        def stopped():
            pid, status = os.waitpid(process.pid, os.WUNTRACED | os.WNOHANG)
            if not pid:
                return False
            if os.WIFSTOPPED(status):
                return True
            process.returncode = os.waitstatus_to_exitcode(status)
            raise RuntimeError("Owned server exited before suspension acknowledgement")

        wait_for(stopped, 5)
        yield
    finally:
        process.send_signal(signal.SIGCONT)


def require_restart_denial(statuses):
    assert statuses == [302, 302], f"Old memory-session cookies survived restart: {statuses}"


def require_clean_shutdown(shutdown):
    assert shutdown["shutdown_clean"], f"Unclean owned server shutdown: {shutdown}"


def decoded_pixels(client, raw):
    decode = "from PIL import Image; import sys,io,struct; im=Image.open(io.BytesIO(sys.stdin.buffer.read())).convert('RGBA'); sys.stdout.buffer.write(struct.pack('!II',*im.size)+im.tobytes())"
    return client.command("python", "-c", decode, data=raw).stdout


def wait_for_pixels(client, expected):
    def received():
        raw = client.paste("image/png")
        return raw.startswith(b"\x89PNG\r\n\x1a\n") and decoded_pixels(client, raw) == expected
    wait_for(received)



class Client:
    def __init__(self, harness, name):
        self.h = harness
        self.name = name
        self.process = None
        self.output = bytearray()
        self.history = bytearray()
        self.pid = None
        self.log_history = []

    def command(self, *args, data=None, check=True):
        return self.h.docker("exec", "-i", self.name, *args, data=data, check=check)

    def start(self, password):
        self.process = subprocess.Popen(
            self.h.dc + ["exec", "-i", self.name, "python", "/opt/ClipCascade/main.py",
                         "--gui", "false", "--xmode", "true"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.await_output("username [")
        for expected, answer in [("password:", "p2p_e2e"),
                                 ("server url [", password),
                                 ("Enable encryption", ""),
                                 ("Show connection status notifications", "y"),
                                 ("Show advanced settings", "n"),
                                 ("Choice:", "n")]:
            self.send(answer)
            self.await_output(expected)
        settings = json.loads(self.command("python", "-c", "import json; d=json.load(open('/opt/ClipCascade/DATA')); print(json.dumps({k:d[k] for k in ('cipher_enabled','hash_rounds','salt','server_mode','username')}))").stdout)
        assert settings == {"cipher_enabled": True, "hash_rounds": 664937, "salt": "", "server_mode": "P2P", "username": "p2p_e2e"}
        self.h.event("stock_login_settings", client=self.name, **settings)
        self.pid = int(self.command("pgrep", "-f", "^python /opt/ClipCascade/main.py").stdout)

    def pump(self):
        while select.select([self.process.stdout], [], [], 0)[0]:
            block = os.read(self.process.stdout.fileno(), 65536)
            if not block:
                break
            self.output.extend(block)
            self.history.extend(block)

    def await_output(self, text):
        def found():
            self.pump()
            if self.process.poll() is not None:
                raise RuntimeError("Stock client exited: " + self.output.decode(errors="replace")[-2000:])
            return text.encode() in self.output
        wait_for(found, 45)

    def send(self, text):
        self.process.stdin.write((text + "\n").encode())
        self.process.stdin.flush()

    def refresh_menu(self):
        self.pump()
        self.output.clear()
        self.send("")
        self.await_output("Choice:")
        return self.output.decode(errors="replace")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.command("kill", "-INT", str(self.pid), check=False)
            try:
                self.process.wait(timeout=12)
            except subprocess.TimeoutExpired:
                self.command("kill", "-TERM", str(self.pid), check=False)
                self.process.wait(timeout=5)
        self.pump()
        self.log_history.append(self.command("cat", "/opt/ClipCascade/clipcascade_log.log", check=False).stdout)

    def copy(self, raw, mime="UTF8_STRING"):
        self.command("sh", "-c", 'xclip -selection clipboard -t "$1" >/dev/null 2>&1', "copy", mime, data=raw)

    def paste(self, mime="UTF8_STRING"):
        return self.command("xclip", "-selection", "clipboard", "-t", mime, "-o", check=False).stdout


class Harness:
    def __init__(self, args):
        self.args = args
        self.dc = ["docker", "--config", str(args.docker_config), "-H", args.docker_host]
        self.prefix = "cc-p2p-" + secrets.token_hex(4)
        self.clients = []
        self.server = None
        self.log = None
        self.port = None
        self.events = []
        self.out = args.output.resolve()
        self.out.mkdir(parents=True, exist_ok=False)
        self.runtime = tempfile.TemporaryDirectory(prefix=self.prefix)
        self.private = Path(self.runtime.name)
        self.admin = None
        self.meta = {"server": args.server, "topology": "official Linux release package CLI <-> same package CLI; independent Xvfb containers",
                     "base_sha": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                     "client_archive_sha256": sha(args.archive.read_bytes()),
                     "encryption": {"enabled": True, "kdf": "PBKDF2-HMAC-SHA256", "iterations": 664937, "extra_salt": "", "cipher": "AES-256-GCM"}}
        assert self.meta["client_archive_sha256"] == "6d2a01646e29c48cf97a5a58d2cc9ab22b26009dad8bd8ede7920ee249ebfd92"

    def docker(self, *args, data=None, check=True):
        return subprocess.run(self.dc + list(args), input=data, capture_output=True, check=check, timeout=35)

    def event(self, kind, **fields):
        item = {"event": kind, **fields}
        self.events.append(item)
        (self.out / "events.json").write_text(json.dumps(self.events, ensure_ascii=False, indent=2) + "\n")
        print(json.dumps(item, ensure_ascii=False), flush=True)

    def start_server(self):
        if self.log is not None:
            self.log.close()
        self.log = open(self.private / "server.log", "ab")
        self.server = subprocess.Popen(self.server_cmd, cwd=self.private, env=self.env,
                                       stdout=self.log, stderr=subprocess.STDOUT)
        wait_ready(self.server, self.base)

    def setup(self):
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            self.port = reservation.getsockname()[1]
        self.base = f"http://127.0.0.1:{self.port}"
        self.client_base = f"http://host.docker.internal:{self.port}"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("CLIPCASCADE_", "CC_", "SPRING_", "SERVER_", "APP_"))
                    and k not in ("JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS", "_JAVA_OPTIONS")}
        if self.args.server == "rust":
            self.admin_password = secrets.token_urlsafe(32)
            secret = self.private / "bootstrap"
            secret.write_text(self.admin_password)
            secret.chmod(0o600)
            self.env.update(CLIPCASCADE_BIND=f"127.0.0.1:{self.port}",
                CLIPCASCADE_DATABASE_URL=f"sqlite://{self.private}/server.sqlite",
                CLIPCASCADE_BOOTSTRAP_USERNAME="admin", CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=str(secret),
                CLIPCASCADE_P2P_ENABLED="true", CLIPCASCADE_P2P_STUN_URL="stun:127.0.0.1:9",
                CLIPCASCADE_COOKIE_SECURE="false", CLIPCASCADE_SESSION_PERSISTENCE_ENABLED="false")
            self.server_cmd = [str(self.args.binary.resolve())]
            self.meta["server_binary_sha256"] = sha(self.args.binary.read_bytes())
        else:
            ref = load_reference()
            self.meta["java_reference"] = {**ref, "verified_sha256": verify_artifact(self.args.jar, ref)}
            self.admin_password = "admin123"
            self.env.update(CC_PORT=str(self.port), CC_P2P_ENABLED="true", CC_P2P_STUN_URL="stun:127.0.0.1:9",
                CC_SIGNUP_ENABLED="false", CC_DONATIONS_ENABLED="false", CC_SESSION_PERSISTENCE_ENABLED="false",
                CC_EXTERNAL_BROKER_ENABLED="false", CC_BFA_CACHE_ENABLED="false")
            self.server_cmd = [self.args.java, "-jar", str(self.args.jar.resolve()), "--server.address=127.0.0.1"]
        self.start_server()
        self.admin = HttpClient(self.base).login("admin", self.admin_password)
        self.password = secrets.token_urlsafe(24)
        response = self.admin.request("POST", "/admin/register-user", json={"username": "p2p_e2e", "password": digest(self.password), "role": "USER", "enabled": True})
        assert response.status_code == 200
        self.docker("network", "create", self.prefix)
        self.meta["docker_image"] = json.loads(self.docker("image", "inspect", self.args.image).stdout)[0]["Id"]
        self.meta["port"] = self.port
        for label in ("a", "b"):
            name = self.prefix + "-" + label
            c = Client(self, name)
            # Track before Docker can create it and then time out locally.
            self.clients.append(c)
            self.docker("run", "-d", "--name", name, "--network", self.prefix, self.args.image)
            self.docker("exec", "-d", name, "Xvfb", ":99", "-screen", "0", "800x600x24", "-nolisten", "tcp")
            wait_for(lambda: c.command("test", "-S", "/tmp/.X11-unix/X99", check=False).returncode == 0)
            pref = {"server_url": self.client_base, "username": "p2p_e2e", "cipher_enabled": True,
                    "hash_rounds": 664937, "salt": "", "notification": False, "update_notifications": False,
                    "download_notifications": False, "clipboard_notifications": False,
                    "use_keyring": False, "save_password": False, "send_clipboard": True, "receive_clipboard": True,
                    "default_file_download_location": "/tmp", "hide_login_success_dialog": True}
            c.command("sh", "-c", "umask 077; cat > /opt/ClipCascade/DATA", data=json.dumps(pref).encode())
            # Private capture: never copied to the host or committed, includes login traffic.
            self.docker("exec", "-d", name, "tcpdump", "-U", "-i", "eth0", "-w", "/tmp/private.pcap")
            c.copy(("CC-P2P isolated initial " + label).encode())
        self.meta["runtime"] = self.clients[0].command("python", "-m", "pip", "freeze").stdout.decode()
        self.meta["environment"] = self.clients[0].command("sh", "-c", "uname -a; python --version; Xvfb -help 2>&1 | head -2").stdout.decode()
        self.meta["release_files"] = self.clients[0].command("sh", "-c", "find /opt/ClipCascade -name '*.py' -o -name requirements.txt -o -name pyproject.toml | sort | xargs sha256sum").stdout.decode()
        with tarfile.open(self.args.archive) as archive:
            expected = {"/opt/" + m.name: sha(archive.extractfile(m).read()) for m in archive.getmembers()
                        if m.isfile() and (m.name.endswith(".py") or m.name.endswith(("/requirements.txt", "/pyproject.toml")))}
        observed = {line.split(maxsplit=1)[1].strip(): line.split()[0] for line in self.meta["release_files"].splitlines()}
        assert observed == expected, "Container app files differ from the verified official archive"
        for c in self.clients[1:]:
            assert c.command("sh", "-c", "find /opt/ClipCascade -name '*.py' -o -name requirements.txt -o -name pyproject.toml | sort | xargs sha256sum").stdout.decode() == self.meta["release_files"]
        self.meta["official_archive_files_verified"] = len(expected)
        self.meta["python_executable_sha256"] = self.clients[0].command("sha256sum", "/usr/local/bin/python3.12").stdout.decode().split()[0]
        # Prove isolation before starting either application.
        assert self.clients[0].paste() != self.clients[1].paste()
        self.event("clipboard_isolation", distinct_initial_values=True, containers=2, independent_x_servers=2)
        for c in self.clients:
            c.start(self.password)
        wait_for(lambda: all("Peers: 1" in c.refresh_menu() for c in self.clients), timeout=45)
        self.event("stock_data_channel_open", menus=[c.refresh_menu() for c in self.clients])

    def text(self, src, dst, label):
        raw = (f"CC-P2P {label}: Привет 👋\nsegunda línea ñ\n" + secrets.token_hex(8)).encode()
        src.copy(raw)
        wait_for(lambda: dst.paste() == raw)
        self.event("text_exact", direction=label, utf8=raw.decode(), bytes=len(raw), sha256=sha(raw))

    def media(self, src, dst, label):
        # Fixture generation and independent decoding only; the client stays unchanged.
        color = (20, 220, 60) if label == "a-to-b" else (10, 40, 210)
        make = f"from PIL import Image; import sys; im=Image.new('RGB',(17,13),{color!r}); im.putpixel((8,6),(230,20,180)); im.save(sys.stdout.buffer,format='PNG')"
        raw = src.command("python", "-c", make).stdout
        src.copy(raw, "image/png")
        expected = decoded_pixels(src, raw)
        wait_for_pixels(dst, expected)
        self.event("image_exact_pixels", direction=label, size=[17, 13], rgba_sha256=sha(expected[8:]))
        raw = bytes(range(256)) + b"CC-P2P synthetic file\x00\xff\n" + label.encode()
        filename = f"cc-p2p-{label}.bin"
        src.command("sh", "-c", "cat > /tmp/" + filename, data=raw)
        src.copy(("file:///tmp/" + filename + "\r\n").encode(), "text/uri-list")
        menu = wait_for(lambda: (m if "Download" in m else None) if (m := dst.refresh_menu()) else None)
        choice = re.search(r"(\d+)\s*\. .*Download", menu)
        assert choice, menu
        dst.output.clear()
        dst.send(choice[1])
        wait_for(lambda: dst.command("test", "-f", "/tmp/" + filename, check=False).returncode == 0)
        dst.await_output("Choice:")
        got = dst.command("cat", "/tmp/" + filename).stdout
        assert got == raw
        self.event("file_exact", direction=label, filename=filename, bytes=len(raw), sha256=sha(raw))

    def run(self):
        self.setup()
        a, b = self.clients
        self.text(a, b, "a-to-b")
        self.text(b, a, "b-to-a")
        # The OS stops every server thread. Successful transfer cannot be server relay.
        with suspended(self.server):
            self.text(a, b, "a-to-b-server-suspended")
            self.text(b, a, "b-to-a-server-suspended")
            self.event("server_suspended_direct_transfer", signal="SIGSTOP", server_pid=self.server.pid,
                       stopped_state_acknowledged=True)
        self.media(a, b, "a-to-b")
        self.media(b, a, "b-to-a")
        b.stop()
        b.output.clear()
        # A normal fresh login uses the same UI path, with a fresh private profile.
        b.command("python", "-c", "import json; p='/opt/ClipCascade/DATA'; d=json.load(open(p)); d.update(cookie=None,hashed_password=None,password='',csrf_token=''); open(p,'w').write(json.dumps(d))")
        b.start(self.password)
        wait_for(lambda: "Peers: 1" in b.refresh_menu(), 45)
        self.text(a, b, "after-client-restart-a-to-b")
        self.text(b, a, "after-client-restart-b-to-a")
        self.event("client_restart_completed")
        shutdown = stop_server(self.server, expected_exit_codes=(0,) if self.args.server == "rust" else (143,))
        self.event("server_restart_stop", **shutdown)
        require_clean_shutdown(shutdown)
        self.start_server()
        # Observe automatic recovery without assuming in-memory HTTP sessions survive.
        time.sleep(12)
        statuses = [int(c.command("python", "-c", "import requests,json; d=json.load(open('/opt/ClipCascade/DATA')); print(requests.get(d['server_url']+'/whoami',cookies=d['cookie'],allow_redirects=False,timeout=5).status_code)").stdout) for c in self.clients]
        self.event("server_restart_observation", old_client_session_http_status=statuses, observation_seconds=12, menus=[c.refresh_menu() for c in self.clients])
        require_restart_denial(statuses)
        for c in self.clients:
            c.stop()
            c.output.clear()
            c.command("python", "-c", "import json; p='/opt/ClipCascade/DATA'; d=json.load(open(p)); d.update(cookie=None,hashed_password=None,password='',csrf_token=''); open(p,'w').write(json.dumps(d))")
            c.start(self.password)
        wait_for(lambda: all("Peers: 1" in c.refresh_menu() for c in self.clients), 45)
        self.text(a, b, "after-server-relogin-a-to-b")
        self.text(b, a, "after-server-relogin-b-to-a")
        self.event("server_restart_explicit_relogin_completed")

    def evidence(self):
        assigned = []
        for index, c in enumerate(self.clients):
            label = "ab"[index]
            if c.process:
                c.pump()
                (self.out / f"client-{label}-console.txt").write_bytes(bytes(c.history))
            log = c.command("cat", "/opt/ClipCascade/clipcascade_log.log", check=False).stdout
            (self.out / f"client-{label}.log").write_bytes(b"\n--- client generation ---\n".join([*c.log_history, log]))
            c.command("pkill", "-INT", "tcpdump", check=False)
            # Retain only parsed signaling facts; SDP contains ICE credentials, so never save it.
            result = c.command("tshark", "-r", "/tmp/private.pcap", "-d", f"tcp.port=={self.port},http", "-Y", "websocket", "-T", "fields", "-e", "websocket.payload.text", "-E", "occurrence=a", "-E", "aggregator=|", check=False)
            signals = []
            for line in result.stdout.decode().splitlines():
                for fragment in line.split("|"):
                    try:
                        item = json.loads(fragment)
                    except (ValueError, UnicodeDecodeError):
                        continue
                    safe = {k: item[k] for k in ("type", "peerId", "peerIds", "peers", "fromPeerId", "toPeerId") if k in item}
                    for field in ("offer", "answer"):
                        if isinstance(item.get(field), dict):
                            description = item[field]
                            safe[field] = {"type": description.get("type"), "sdp_transport_lines": [line for line in description.get("sdp", "").splitlines() if line.startswith(("m=application ", "a=sctp-port:", "a=setup:", "a=candidate:"))]}
                    signals.append(safe)
            assigned.append([item["peerId"] for item in signals if item.get("type") == "ASSIGNED_ID"])
            (self.out / f"client-{label}-signaling.json").write_text(json.dumps(signals, indent=2) + "\n")
            traffic = c.command("tshark", "-r", "/tmp/private.pcap", "-Y", "dtls", "-T", "fields", "-e", "ip.src", "-e", "udp.srcport", "-e", "ip.dst", "-e", "udp.dstport", "-e", "dtls.record.content_type", check=False).stdout
            (self.out / f"client-{label}-dtls.tsv").write_bytes(traffic)
            paths = c.command("tshark", "-r", "/tmp/private.pcap", "-d", f"tcp.port=={self.port},http", "-Y", "http.request", "-T", "fields", "-e", "http.request.method", "-e", "http.request.uri", check=False).stdout
            (self.out / f"client-{label}-http-paths.tsv").write_bytes(paths)
        self.meta["events"] = len(self.events)
        self.meta["assigned_ids"] = assigned
        if self.meta.get("result") == "passed":
            assert len(assigned) == 2 and len(assigned[0]) >= 2 and len(assigned[1]) >= 3, "Missing captured reconnect identities"
            flat = [peer for group in assigned for peer in group]
            assert len(set(flat)) == len(flat), "Reconnected peer IDs were not fresh"
            for label in "ab":
                signals = json.loads((self.out / f"client-{label}-signaling.json").read_text())
                assert {"OFFER", "ANSWER", "PEER_LIST", "ASSIGNED_ID"} <= {s.get("type") for s in signals}
                assert (self.out / f"client-{label}-dtls.tsv").stat().st_size > 0
                assert "/clipsocket" not in (self.out / f"client-{label}-http-paths.tsv").read_text()
            self.meta["captured_transport_evidence_verified"] = True

    def cleanup(self):
        errors = []

        def attempt(label, action):
            try:
                return action()
            except BaseException as error:
                errors.append({"resource": label, "error_type": type(error).__name__})
                return None

        # Resume first: a broken Docker connection must never strand the server.
        if self.server:
            attempt("server-resume", lambda: self.server.send_signal(signal.SIGCONT))
            shutdown = attempt("server-stop", lambda: stop_server(
                self.server, expected_exit_codes=(0,) if self.args.server == "rust" else (143,)))
            self.meta["shutdown"] = shutdown
            if shutdown:
                attempt("server-clean-shutdown", lambda: require_clean_shutdown(shutdown))
        for c in self.clients:
            if c.process:
                attempt(c.name + "-client", c.stop)
            def remove_container(c=c):
                result = self.docker("rm", "-f", c.name, check=False)
                if result.returncode and b"no such container" not in result.stderr.lower():
                    raise RuntimeError("Owned container removal failed")
            attempt(c.name + "-remove", remove_container)
        # Missing networks after a partial setup are harmless; daemon/transport
        # errors still make removal unverifiable and therefore fail the run.
        def remove_network():
            result = self.docker("network", "rm", self.prefix, check=False)
            if result.returncode and b"not found" not in result.stderr.lower():
                raise RuntimeError("Owned network removal failed")
        attempt("network-remove", remove_network)
        if self.admin:
            attempt("admin-session", self.admin.close)
        if self.log:
            attempt("server-log", self.log.close)
        attempt("private-runtime", self.runtime.cleanup)
        self.meta["private_runtime_removed"] = not self.private.exists()
        if self.port is not None:
            with socket.socket() as probe:
                self.meta["port_closed"] = probe.connect_ex(("127.0.0.1", self.port)) != 0
        else:
            self.meta["port_closed"] = True
        # A failed inspect is not proof of absence (the daemon may be down).
        def containers_absent():
            names = self.docker("ps", "-a", "--format", "{{.Names}}").stdout.decode().splitlines()
            return all(c.name not in names for c in self.clients)
        self.meta["containers_removed"] = attempt("containers-inspect", containers_absent) is True
        if not all(self.meta[k] for k in ("private_runtime_removed", "port_closed", "containers_removed")):
            errors.append({"resource": "cleanup-verification", "error_type": "IncompleteCleanup"})
        self.meta["cleanup_errors"] = errors
        if errors:
            self.meta["result"] = "failed-cleanup"
        (self.out / "run.json").write_text(json.dumps(self.meta, indent=2) + "\n")
        if errors:
            raise RuntimeError("Owned resource cleanup failed; see run.json")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--server", choices=["rust", "java"], default="rust")
    p.add_argument("--binary", type=Path, default=ROOT / "target/debug/clipcascade-rs")
    p.add_argument("--jar", type=Path)
    p.add_argument("--java", default="java")
    p.add_argument("--archive", required=True, type=Path)
    p.add_argument("--image", default="clipcascade-p2p-e2e:local")
    p.add_argument("--docker-config", required=True, type=Path)
    p.add_argument("--docker-host", default="unix:///Users/max/.docker/run/docker.sock")
    p.add_argument("--output", required=True, type=Path)
    args = p.parse_args()
    signal.signal(signal.SIGTERM, interrupted)
    h = Harness(args)
    try:
        h.run()
        h.meta["result"] = "passed"
    except BaseException as error:
        h.meta["result"] = "failed"
        h.meta["error_type"] = type(error).__name__
        raise
    finally:
        try:
            h.evidence()
        except BaseException:
            h.meta["result"] = "failed-evidence"
            raise
        finally:
            h.cleanup()


if __name__ == "__main__":
    main()
