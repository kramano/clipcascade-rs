"""Optional interactive desktop witness using the existing HTTP/STOMP test driver.

Run with python -i; commands are documented in docs/desktop-e2e.md.
No desktop modules are imported, and no system clipboard is accessed here.
Requires pycryptodome and Pillow in the environment or WORK/peer-deps.
Only metadata, hashes and synthetic equality checks are written to events.json.
"""

import atexit
import base64
import hashlib
import io
import json
import os
import struct
import sys
import threading
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
WORK = Path(os.environ["CC_DESKTOP_WORKDIR"]).resolve()
WORK.mkdir(parents=True, exist_ok=True)
sys.path[:0] = [str(ROOT), str(WORK / "peer-deps")]
from tests.support.client import HttpClient, StompClient, digest
from Crypto.Cipher import AES
from PIL import Image

info = json.loads(Path(os.environ["CC_DESKTOP_CONNECTION_FILE"]).read_text())
base = info["base_url"]
username = "desktop_e2e"
password = os.environ["CC_DESKTOP_PASSWORD"]

assert (
    urlsplit(base).hostname == "127.0.0.1"
), "Only a disposable loopback stand is supported"
if (WORK / "profile/Library/Application Support/ClipCascade/DATA").exists():
    raise FileExistsError("Use a fresh disposable CC_DESKTOP_WORKDIR")
admin = HttpClient(base).login(info["admin_user"], info["admin_password"])
r = admin.request(
    "POST",
    "/admin/register-user",
    json={
        "username": username,
        "password": digest(password),
        "role": "USER",
        "enabled": True,
    },
)
assert r.status_code == 200, r.status_code
key = hashlib.pbkdf2_hmac(
    "sha256", password.encode(), (username + password).encode(), 664937, 32
)
events = []
peers = {}
stop = threading.Event()
event_lock = threading.Lock()
expected = {
    "text": "CC-E2E mac→peer: Привет 👋\nsegunda línea ñ",
    "reverse": "CC-E2E peer→mac: Получено ✅\ntercera línea ñ",
}


def unpack(raw):
    assert raw[:4] == b"CCB1"
    n = struct.unpack(">I", raw[4:8])[0]
    return json.loads(raw[8 : 8 + n]), raw[8 + n :]


def pack(header, raw):
    h = json.dumps(header, ensure_ascii=False, separators=(",", ":")).encode()
    return b"CCB1" + struct.pack(">I", len(h)) + h + raw


def decrypt_frame(frame):
    if frame.body[:4] == b"CCB1":
        env, raw = unpack(frame.body)
        assert env["encrypted"] is True
        n = raw[0]
        raw = AES.new(key, AES.MODE_GCM, nonce=raw[1 : 1 + n]).decrypt_and_verify(
            raw[1 + n + 16 :], raw[1 + n : 1 + n + 16]
        )
        inner, payload = unpack(raw)
        assert inner["type"] == env["type"]
        return "CCB1", env["type"], payload, inner
    env = json.loads(frame.body)
    enc = {k: base64.b64decode(v) for k, v in json.loads(env["payload"]).items()}
    raw = AES.new(key, AES.MODE_GCM, nonce=enc["nonce"]).decrypt_and_verify(
        enc["ciphertext"], enc["tag"]
    )
    return "JSON", env.get("type", "text"), raw, {}


def record(event):
    if event.get("files"):
        event["file_sizes"] = [item[1] for item in event.pop("files")]
    if (
        event.get("event") == "recipients"
        and events
        and events[-1].get("event") == "recipients"
        and events[-1].get("count") == event.get("count")
    ):
        return
    with event_lock:
        events.append(event)
        print(json.dumps(event, ensure_ascii=False), flush=True)
        (WORK / "events.json").write_text(
            json.dumps(events, ensure_ascii=False, indent=2)
        )


def reader(name, sock):
    while not stop.is_set():
        try:
            f = sock.receive(timeout=1)
        except TimeoutError:
            continue
        except Exception as e:
            record({"peer": name, "event": "closed", "error_type": type(e).__name__})
            return
        if f.body.startswith(b"{"):
            v = json.loads(f.body)
            if v.get("_cc_control") == "relay-recipients":
                sock.snapshots.append(v)
                record(
                    {
                        "peer": name,
                        "event": "recipients",
                        "count": len(v["recipients"]),
                        "binary_count": sum(bool(x["binary"]) for x in v["recipients"]),
                        "revision": v["revision"],
                    }
                )
                continue
        try:
            form, kind, raw, inner = decode(f)
            record(
                {
                    "peer": name,
                    "event": "authenticated_decrypt",
                    "format": form,
                    "type": kind,
                    "bytes": len(raw),
                    "sha256": hashlib.sha256(raw).hexdigest(),
                    "matches_synthetic_text": raw == expected["text"].encode(),
                    "matches_reverse_text": raw == expected["reverse"].encode(),
                    "files": inner.get("files"),
                }
            )
        except Exception as e:
            record(
                {
                    "peer": name,
                    "event": "decode_failure",
                    "error_type": type(e).__name__,
                }
            )


def connect(name="binary", binary=True):
    if name in peers:
        peers[name][1].close()
        peers[name][0].close()
    http = HttpClient(base).login(username, password)
    before = {
        p["id"]
        for p in http.request("GET", "/clipbinary/recipients").json()["recipients"]
    }
    caps = {
        "x-clipcascade-recipient-updates": "1",
        "x-clipcascade-no-self-echo": "true",
    }
    if binary:
        caps["x-clipcascade-binary"] = "ccb1"
    sock = StompClient(http, caps)
    sock.subscribe()
    added = {p["id"] for p in sock.snapshots[-1]["recipients"]} - before
    assert (
        len(added) == 1
    ), "Another connection joined concurrently; retry witness setup"
    sock.witness_id = added.pop()
    peers[name] = (http, sock)
    print("PEER_READY", name, len(sock.snapshots[-1]["recipients"]), flush=True)
    threading.Thread(target=reader, args=(name, sock), daemon=True).start()


def send_text(text=None):
    text = text or expected["reverse"]
    raw = text.encode()
    cipher = AES.new(key, AES.MODE_GCM)
    ct, tag = cipher.encrypt_and_digest(raw)
    payload = json.dumps(
        {
            k: base64.b64encode(v).decode()
            for k, v in {"nonce": cipher.nonce, "ciphertext": ct, "tag": tag}.items()
        }
    )
    peers["binary"][1].send_json(
        {"type": "text", "payload": payload, "metadata": {"contentSizeBytes": len(raw)}}
    )
    print("SENT_ENCRYPTED_TEXT", len(raw), hashlib.sha256(raw).hexdigest(), flush=True)


def cleanup():
    stop.set()
    for h, s in peers.values():
        try:
            s.close()
            h.close()
        except Exception:
            pass
    admin.close()


atexit.register(cleanup)
profile = WORK / "profile"
pref = profile / "Library/Application Support/ClipCascade"
pref.mkdir(parents=True, exist_ok=True)
profile.chmod(0o700)
(profile / "Downloads").mkdir(exist_ok=True)
data = {
    "server_url": base,
    "username": username,
    "send_clipboard": False,
    "receive_clipboard": True,
    "update_notifications": False,
    "notification": False,
    "use_keyring": False,
    "save_password": False,
    "cipher_enabled": True,
    "default_file_download_location": str(profile / "Downloads"),
}
(pref / "DATA").write_text(json.dumps(data))
(pref / "DATA").chmod(0o600)
print("STAND_READY", base, flush=True)

# Runs only in the independent network test peer; no desktop imports or patches.
fixture_dir = WORK / "fixtures"
fixture_dir.mkdir(exist_ok=True)
(fixture_dir / "cc-e2e-file.bin").write_bytes(
    bytes(range(256)) + b"ClipCascade synthetic file\x00\xff\n"
)
fixture_image = Image.new("RGBA", (16, 16))
fixture_image.putdata(
    [(x * 16, y * 16, (x + y) * 8, 255) for y in range(16) for x in range(16)]
)
fixture_image.save(fixture_dir / "cc-e2e-image.png")
(fixture_dir / "cc-e2e-text.txt").write_text(expected["text"])


def decode(frame):
    form, kind, raw, inner = decrypt_frame(frame)
    if kind == "image":
        image_bytes = base64.b64decode(raw) if form == "JSON" else raw
        actual = Image.open(io.BytesIO(image_bytes)).convert("RGBA")
        expected_image = Image.open(fixture_dir / "cc-e2e-image.png").convert("RGBA")
        record(
            {
                "event": "image_pixels",
                "format": form,
                "size": list(actual.size),
                "exact_rgba": actual.size == expected_image.size
                and actual.tobytes() == expected_image.tobytes(),
            }
        )
    if kind == "files":
        if form == "JSON":
            files = {k: base64.b64decode(v) for k, v in json.loads(raw).items()}
        else:
            files = {}
            offset = 0
            for name, size in inner["files"]:
                files[name] = raw[offset : offset + size]
                offset += size
            assert offset == len(raw)
        expected_file = (fixture_dir / "cc-e2e-file.bin").read_bytes()
        record(
            {
                "event": "file_bytes",
                "format": form,
                "count": len(files),
                "exact_synthetic_file": files == {"cc-e2e-file.bin": expected_file},
            }
        )
    return form, kind, raw, inner


def send_binary(kind, raw, files=None):
    # Discover the desktop by excluding the first peer's own ready identity.
    snapshot = peers["binary"][0].request("GET", "/clipbinary/recipients").json()
    own = peers["binary"][1].witness_id
    targets = [
        x["id"] for x in snapshot["recipients"] if x["binary"] and x["id"] != own
    ]
    assert len(targets) == 1, "Expected exactly one desktop recipient"
    inner = pack({"type": kind, "files": files}, raw)
    c = AES.new(key, AES.MODE_GCM)
    ct, tag = c.encrypt_and_digest(inner)
    body = pack(
        {"type": kind, "encrypted": True, "metadata": {"contentSizeBytes": len(raw)}},
        bytes([len(c.nonce)]) + c.nonce + tag + ct,
    )
    peers["binary"][1].send(
        "SEND",
        {
            "destination": "/app/clipbinary",
            "content-type": "application/octet-stream",
            "x-clipcascade-recipients": ",".join(targets),
        },
        body,
    )
    record(
        {
            "event": "peer_sent",
            "format": "CCB1",
            "type": kind,
            "bytes": len(raw),
            "sha256": hashlib.sha256(raw).hexdigest(),
        }
    )


connect()
print("Synthetic image/file checks ready", flush=True)
