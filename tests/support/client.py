"""Independent HTTP/STOMP test driver. No server implementation imports."""
import hashlib
import json
import time
from collections import deque
from dataclasses import dataclass
from html.parser import HTMLParser
from urllib.parse import urlsplit, urlunsplit

import requests
import websocket


def digest(password):
    return hashlib.sha3_512(password.encode("utf-8")).hexdigest()


class CsrfParser(HTMLParser):
    token = None

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "input" and attrs.get("name") == "_csrf":
            self.token = attrs.get("value")


class HttpClient:
    def __init__(self, base_url):
        self.base_url = base_url.rstrip("/")
        self.session = requests.Session()
        self.session.trust_env = False
        self.csrf = None

    def request(self, method, path, *, csrf=True, **kwargs):
        headers = dict(kwargs.pop("headers", {}))
        if csrf and self.csrf and method.upper() not in ("GET", "HEAD"):
            headers[self.csrf["headerName"]] = self.csrf["token"]
        return self.session.request(method, self.base_url + path, headers=headers,
                                    timeout=10, allow_redirects=False, **kwargs)

    def login(self, username, password, *, success=True):
        page = self.request("GET", "/login")
        assert page.status_code == 200
        parser = CsrfParser()
        parser.feed(page.text)
        assert parser.token, "Login page must contain a CSRF form token"
        response = self.request("POST", "/login", csrf=False, data={
            "username": username, "password": digest(password), "_csrf": parser.token,
        })
        assert response.status_code == 302
        destination = urlsplit(response.headers["Location"])
        if success:
            assert destination.path == "/" and not destination.query
            identity = self.request("GET", "/whoami")
            assert identity.status_code == 200
            assert identity.json()["username"] == username
            token = self.request("GET", "/csrf-token")
            assert token.status_code == 200
            self.csrf = token.json()
            assert all(self.csrf.get(k) for k in ("token", "headerName", "parameterName"))
        else:
            assert destination.path == "/login" and destination.query == "error"
        return self

    def websocket_cookie(self):
        prepared = self.session.prepare_request(requests.Request("GET", self.base_url + "/clipsocket"))
        return prepared.headers.get("Cookie", "")

    def close(self):
        self.session.close()


@dataclass
class Frame:
    command: str
    headers: dict
    body: bytes


def unescape(value):
    output = []
    i = 0
    replacements = {"n": "\n", "r": "\r", "c": ":", "\\": "\\"}
    while i < len(value):
        if value[i] == "\\":
            i += 1
            if i == len(value) or value[i] not in replacements:
                raise ValueError("Invalid STOMP escape")
            output.append(replacements[value[i]])
        else:
            output.append(value[i])
        i += 1
    return "".join(output)


def escape(value):
    return str(value).replace("\\", "\\\\").replace("\r", "\\r").replace("\n", "\\n").replace(":", "\\c")


def encode_frame(command, headers=None, body=b""):
    headers = dict(headers or {})
    if body or command == "SEND":
        headers["content-length"] = str(len(body))
    render = str if command in ("CONNECT", "CONNECTED") else escape
    lines = [command] + [f"{render(k)}:{render(v)}" for k, v in headers.items()]
    return ("\n".join(lines) + "\n\n").encode() + body + b"\0"


class StompParser:
    def __init__(self):
        self.buffer = b""

    def feed(self, chunk):
        self.buffer += chunk
        frames = []
        while True:
            self.buffer = self.buffer.lstrip(b"\r\n")
            # Header lines accept LF and CRLF; preserve body bytes untouched.
            offset = 0
            lines = []
            while True:
                newline = self.buffer.find(b"\n", offset)
                if newline < 0:
                    return frames
                line = self.buffer[offset:newline].rstrip(b"\r")
                offset = newline + 1
                if not line:
                    break
                lines.append(line.decode("utf-8"))
            command = lines[0]
            headers = {}
            for line in lines[1:]:
                key, value = line.split(":", 1)
                if command not in ("CONNECT", "CONNECTED"):
                    key, value = unescape(key), unescape(value)
                headers.setdefault(key, value)
            if "content-length" in headers:
                length = int(headers["content-length"])
                if length < 0:
                    raise ValueError("Negative STOMP length")
                end = offset + length
                if len(self.buffer) <= end:
                    return frames
                if self.buffer[end] != 0:
                    raise ValueError("Missing STOMP terminator")
            else:
                end = self.buffer.find(b"\0", offset)
                if end < 0:
                    return frames
            frames.append(Frame(command, headers, self.buffer[offset:end]))
            self.buffer = self.buffer[end + 1:]


class StompClient:
    def __init__(self, http, capabilities=None):
        parts = urlsplit(http.base_url)
        url = urlunsplit(("wss" if parts.scheme == "https" else "ws", parts.netloc,
                         parts.path + "/clipsocket", "", ""))
        self.ws = websocket.create_connection(url, cookie=http.websocket_cookie(),
                                             timeout=5, subprotocols=["v12.stomp"],
                                             http_no_proxy=[parts.hostname])
        self.parser = StompParser()
        self.pending = deque()
        self.snapshots = []
        try:
            self.send("CONNECT", {"accept-version": "1.2", "host": parts.hostname,
                                  "heart-beat": "0,0", **(capabilities or {})})
            connected = self.receive()
            assert connected.command == "CONNECTED", connected.command
            assert connected.headers["version"] == "1.2"
        except BaseException:
            self.close()
            raise

    def send(self, command, headers=None, body=b""):
        self.ws.send_binary(encode_frame(command, headers, body))

    def receive(self, timeout=5):
        deadline = time.monotonic() + timeout
        while not self.pending:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Timed out awaiting STOMP frame")
            self.ws.settimeout(remaining)
            try:
                opcode, chunk = self.ws.recv_data()
            except websocket.WebSocketTimeoutException as error:
                raise TimeoutError("Timed out awaiting STOMP frame") from error
            if opcode == websocket.ABNF.OPCODE_CLOSE:
                raise ConnectionError("WebSocket closed")
            if isinstance(chunk, str):
                chunk = chunk.encode()
            self.pending.extend(self.parser.feed(chunk))
        return self.pending.popleft()

    def subscribe(self, *, updates=True):
        self.send("SUBSCRIBE", {"id": "clipboard", "destination": "/user/queue/cliptext", "ack": "auto"})
        if updates:
            frame = self.receive()
            assert frame.command == "MESSAGE"
            snapshot = json.loads(frame.body)
            assert snapshot["_cc_control"] == "relay-recipients"
            self.snapshots.append(snapshot)

    def message(self, timeout=5):
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("Timed out awaiting clipboard message")
            frame = self.receive(remaining)
            assert frame.command == "MESSAGE", f"Unexpected STOMP {frame.command}"
            if frame.headers.get("content-type", "").startswith("application/json"):
                value = json.loads(frame.body)
                if isinstance(value, dict) and value.get("_cc_control") == "relay-recipients":
                    self.snapshots.append(value)
                    continue
            return frame

    def send_json(self, payload, headers=None):
        self.send("SEND", {"destination": "/app/cliptext", "content-type": "application/json",
                           **(headers or {})}, json.dumps(payload, ensure_ascii=False).encode())

    def assert_quiet(self, timeout=0.5):
        try:
            frame = self.message(timeout)
        except TimeoutError:
            return
        raise AssertionError(f"Unexpected clipboard frame: {frame.command}")

    def assert_closed(self):
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                self.receive(deadline - time.monotonic())
            except (ConnectionError, websocket.WebSocketConnectionClosedException):
                return
        raise AssertionError("Revoked socket stayed open")

    def close(self):
        self.ws.close(timeout=1)
