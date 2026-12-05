"""Correct negotiation; pinned Java currently fails these assertions.

Explicitly selected separately from the shared compatibility subset, with no
language branching, skip or xfail. See STOMP 1.2 Protocol Negotiation:
https://stomp.github.io/stomp-specification-1.2.html#Protocol_Negotiation
"""
import json
import time
from urllib.parse import urlsplit, urlunsplit

import pytest
import websocket

from tests.support.client import StompParser, encode_frame


def test_missing_accept_version_defaults_to_10(accounts, legacy_sockets):
    client = legacy_sockets(accounts.create().client, version="1.0", omit_accept_version=True)
    client.send_json({"payload": "legacy CONNECT"})
    assert json.loads(client.message().body)["payload"] == "legacy CONNECT"


@pytest.mark.parametrize("command", ["CONNECT", "STOMP"])
def test_unsupported_version_is_rejected(accounts, command):
    owner = accounts.create()
    parts = urlsplit(owner.client.base_url)
    url = urlunsplit(("ws", parts.netloc, "/clipsocket", "", ""))
    ws = websocket.create_connection(url, cookie=owner.client.websocket_cookie(), timeout=5,
                                      subprotocols=["v12.stomp"], http_no_proxy=[parts.hostname])
    try:
        ws.send_binary(encode_frame(command, {"accept-version": "9.9", "host": parts.hostname}))
        parser = StompParser()
        deadline = time.monotonic() + 5
        frames = []
        while not frames:
            ws.settimeout(max(0.001, deadline - time.monotonic()))
            opcode, chunk = ws.recv_data()
            assert opcode != websocket.ABNF.OPCODE_CLOSE, "Missing STOMP version-error response"
            frames.extend(parser.feed(chunk.encode() if isinstance(chunk, str) else chunk))
            assert time.monotonic() < deadline
        assert frames[0].command == "ERROR"
        assert set(frames[0].headers["version"].split(",")) == {"1.0", "1.1", "1.2"}
        ws.settimeout(5)
        try:
            opcode, _ = ws.recv_data()
            assert opcode == websocket.ABNF.OPCODE_CLOSE
        except websocket.WebSocketConnectionClosedException:
            pass
    finally:
        ws.close()
