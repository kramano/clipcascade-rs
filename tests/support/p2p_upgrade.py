"""A TCP upgrade paused before the terminating header line (not yet authenticated)."""
import base64
import secrets
import socket
import ssl
from urllib.parse import urlsplit

import requests

from tests.support.p2p_fixtures import ORIGIN


class PendingUpgrade:
    def __init__(self, http):
        parts = urlsplit(http.base_url)
        sock = socket.create_connection((parts.hostname, parts.port or (443 if parts.scheme == "https" else 80)), timeout=5)
        if parts.scheme == "https":
            sock = ssl.create_default_context().wrap_socket(sock, server_hostname=parts.hostname)
        self.sock = sock
        prepared = http.session.prepare_request(requests.Request("GET", http.base_url + "/p2psignaling"))
        cookie = prepared.headers.get("Cookie", "")
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        request = (f"GET /p2psignaling HTTP/1.1\r\nHost: {parts.netloc}\r\n"
                   f"Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                   f"Sec-WebSocket-Version: 13\r\nOrigin: {ORIGIN}\r\nCookie: {cookie}\r\n")
        self.sock.sendall(request.encode())

    def rejected(self):
        self.sock.sendall(b"\r\n")
        data = b""
        while b"\r\n" not in data and len(data) < 8192:
            chunk = self.sock.recv(1024)
            assert chunk, "HTTP upgrade closed without a response"
            data += chunk
        status = int(data.split(b" ", 2)[1])
        assert status in (302, 401, 403), "Revoked cookie admitted an upgrade"

    def close(self):
        self.sock.close()
