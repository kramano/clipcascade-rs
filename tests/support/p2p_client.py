"""Independent signaling client; recv_frame deliberately avoids automatic pong."""
import json
import struct
import time
from urllib.parse import urlsplit, urlunsplit
from uuid import UUID

import requests
import websocket


class PeerClosed(Exception):
    def __init__(self, code):
        self.code = code
        super().__init__(f"WebSocket closed: {code}")


class Peer:
    def __init__(self, http, *, origin="https://p2p.contract.invalid", cookie=None):
        parts = urlsplit(http.base_url)
        url = urlunsplit(("wss" if parts.scheme == "https" else "ws", parts.netloc,
                          "/p2psignaling", "", ""))
        if cookie is None:
            prepared = http.session.prepare_request(requests.Request("GET", http.base_url + "/p2psignaling"))
            cookie = prepared.headers.get("Cookie", "")
        try:
            self.ws = websocket.create_connection(url, cookie=cookie, origin=origin,
                                                   timeout=5, redirect_limit=0,
                                                   http_no_proxy=[parts.hostname])
        except websocket.WebSocketBadStatusException as error:
            # The library's default message includes response headers/Set-Cookie.
            raise websocket.WebSocketBadStatusException(
                f"P2P upgrade rejected: HTTP {error.status_code}", status_code=error.status_code) from None
        status = self.ws.handshake_response.status
        if status != 101:
            self.ws.shutdown()
            raise websocket.WebSocketBadStatusException("Upgrade rejected", status_code=status)
        self.id = None
        self.pings = []

    def frame(self, timeout=5):
        self.ws.settimeout(timeout)
        frame = self.ws.recv_frame()  # NOT recv_data_frame: that method auto-pongs.
        if frame.opcode == websocket.ABNF.OPCODE_CLOSE:
            code = struct.unpack("!H", frame.data[:2])[0] if len(frame.data) >= 2 else None
            try:
                self.ws.send_close(code or 1000)
            except (BrokenPipeError, ConnectionResetError, websocket.WebSocketConnectionClosedException):
                # The peer's close frame is already evidence. Failure to reply
                # after TCP shutdown must not discard its observed close code.
                pass
            finally:
                self.ws.shutdown()
            raise PeerClosed(code)
        return frame

    def text(self, timeout=5):
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise websocket.WebSocketTimeoutException("Signaling deadline exceeded")
            frame = self.frame(remaining)
            if frame.opcode == websocket.ABNF.OPCODE_PING:
                self.pings.append(time.monotonic())
                self.ws.pong(frame.data)
            else:
                assert frame.opcode == websocket.ABNF.OPCODE_TEXT, "Expected text signaling frame"
                return frame.data.decode("utf-8")

    def assigned(self):
        msg = json.loads(self.text())
        assert msg.get("type") == "ASSIGNED_ID", "Assignment must precede peer list"
        self.id = msg["peerId"]
        assert str(UUID(self.id)) == self.id
        return self

    def listed(self, peers):
        msg = json.loads(self.text())
        assert msg.get("type") == "PEER_LIST"
        values = msg["peers"]
        assert isinstance(values, list) and len(values) == len(set(values))
        assert set(values) == {peer.id for peer in peers}, "Full same-user membership mismatch"

    def send(self, value, *, binary=False):
        wire = value if isinstance(value, (str, bytes)) else json.dumps(value, ensure_ascii=False)
        if binary:
            self.ws.send_binary(wire.encode() if isinstance(wire, str) else wire)
        else:
            self.ws.send(wire)
        return wire

    def silent(self, duration=0.5):
        try:
            self.text(duration)
        except websocket.WebSocketTimeoutException:
            return
        raise AssertionError("Unexpected signaling delivery in bounded negative window")

    def closed(self, code=1008, timeout=5, members=()):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                text = self.text(max(0.001, deadline - time.monotonic()))
            except PeerClosed as error:
                assert error.code == code, f"Expected close {code}, got {error.code}"
                return
            # User-wide revoke may emit intermediate leave snapshots before this close.
            msg = json.loads(text)
            assert members and msg.get("type") == "PEER_LIST", "Expected WebSocket close"
            values = msg["peers"]
            assert self.id in values and len(values) == len(set(values))
            assert set(values) <= {peer.id for peer in members}
        raise AssertionError("Close deadline exceeded")

    def close(self):
        self.ws.close(timeout=0.2)


def joined(connect, http, existing=()):
    peer = connect(http).assigned()
    members = [*existing, peer]
    for member in members:
        member.listed(members)
    return peer


def signal(sender, target, *, kind="OFFER", payload=None):
    value = {"type": kind, "toPeerId": target.id, "fromPeerId": sender.id,
             "opaque": payload if payload is not None else [None, "é☃\u0000", {"n": 7}]}
    wire = sender.send(value)
    assert target.text() == wire, "Signaling payload bytes must be preserved"
