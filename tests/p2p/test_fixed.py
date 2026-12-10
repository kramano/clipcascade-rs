"""Passing wire scenarios shared by disposable P2P implementations."""
import json
from contextlib import closing
from uuid import uuid4

import pytest
import websocket

from tests.support.client import HttpClient
from tests.support.p2p_client import joined, signal
from tests.support.p2p_fixtures import validate_profile


def test_mode_and_stun(admin):
    validate_profile(admin)


def test_authenticated_upgrade_and_origin(accounts, connect, base_url):
    owner = accounts.create()
    with closing(HttpClient(base_url)) as anonymous:
        with pytest.raises(websocket.WebSocketBadStatusException) as caught:
            connect(anonymous)
        assert caught.value.status_code in (302, 401, 403)
    with pytest.raises(websocket.WebSocketBadStatusException) as caught:
        connect(owner.client, origin="https://foreign.invalid")
    assert caught.value.status_code == 403
    peer = joined(connect, owner.client)
    signal(peer, peer)


def test_join_leave_reconnect_third_peer(accounts, connect):
    owner, foreign = accounts.create(), accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, accounts.login(owner.username, owner.password), [a])
    c = joined(connect, owner.client, [a, b])
    outsider = joined(connect, foreign.client)
    ids = {a.id, b.id, c.id, outsider.id}
    assert len(ids) == 4
    b.close()
    a.listed([a, c])
    c.listed([a, c])
    replacement = joined(connect, owner.client, [a, c])
    assert replacement.id not in ids, "Reconnect must issue a fresh UUID"
    a.send({"type": "OFFER", "toPeerId": b.id, "opaque": "stale"})
    signal(a, replacement)
    a.silent()
    c.silent()
    outsider.silent()
    replacement.silent()


@pytest.mark.parametrize("kind", ["OFFER", "ANSWER", "ICE_CANDIDATE"])
def test_opaque_forwarding_and_self(accounts, connect, kind):
    owner = accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, owner.client, [a])
    for target in (a, b):
        value = {"type": kind, "toPeerId": target.id, "data": [None, True, 9, "é😀\u0000"],
                 "offer": {"sdp": "opaque\r\n"}, "answer": False, "candidate": [1, {}]}
        value["fromPeerId"] = a.id
        wire = json.dumps(value, ensure_ascii=False, indent=2) + "  "
        a.send(wire)
        assert target.text() == wire
    a.silent()
    b.silent()


@pytest.mark.parametrize("value", [None, [], 12, "scalar", {}, {"type": None},
    {"type": ["OFFER"]}, {"type": "OFFER"}, {"type": "OFFER", "toPeerId": None},
    {"type": "OFFER", "toPeerId": []}, {"type": "OFFER", "toPeerId": {}},
    {"type": "OFFER", "toPeerId": 123}, {"type": "UNKNOWN"}])
def test_wrong_shapes_are_ignored(accounts, connect, value):
    a = joined(connect, accounts.create().client)
    a.send(json.dumps(value))
    signal(a, a, payload="after-invalid")
    a.silent()


def test_unknown_and_foreign_targets(accounts, connect):
    owner, foreign = accounts.create(), accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, foreign.client)
    for target in (str(uuid4()), b.id):
        a.send({"type": "OFFER", "toPeerId": target, "opaque": "forbidden"})
    a.send({"type": "unknown", "toPeerId": a.id})
    signal(a, a, payload="barrier")
    a.silent()
    b.silent()


@pytest.mark.parametrize("wire", ["{", "{broken", "\x00"])
def test_malformed_frame_closes_1011(accounts, connect, wire):
    a = joined(connect, accounts.create().client)
    a.send(wire)
    a.closed(1011)


def test_empty_text_and_binary_utf8(accounts, connect):
    a = joined(connect, accounts.create().client)
    a.send("")
    a.send(" ")
    a.send("\n")
    a.send(b"", binary=True)
    wire = json.dumps({"type": "OFFER", "toPeerId": a.id, "data": "😀é", "fromPeerId": a.id}, ensure_ascii=False)
    a.send(wire, binary=True)
    assert a.text() == wire
    # Java converts invalid UTF-8 binary with replacement, then forwards TEXT.
    invalid = ('{"type":"ANSWER","toPeerId":"' + a.id + '","fromPeerId":"' + a.id + '","data":"').encode() + b'\xff"}'
    a.send(invalid, binary=True)
    assert a.text() == invalid.decode("utf-8", errors="replace")


def test_mutation_without_authority_preserves_peers(admin, accounts, connect):
    owner, foreign = accounts.create(), accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, foreign.client)
    assert foreign.client.request("DELETE", "/admin/logout-user-session", json={"username": owner.username}).status_code == 403
    assert admin.request("DELETE", "/admin/logout-user-session", csrf=False,
                         json={"username": owner.username}).status_code == 403
    signal(a, a, payload="not-revoked")
    signal(b, b, payload="foreign-not-revoked")
    a.send({"type": "ANSWER", "toPeerId": b.id, "data": "no-foreign-delivery"})
    signal(a, a, payload="barrier")
    b.silent()


def test_client_close_is_acknowledged(accounts, connect):
    owner = accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, owner.client, [a])
    a.ws.send_close(1000)
    a.closed(1000)
    b.listed([b])
    signal(b, b, payload="survivor-after-close-handshake")


def test_client_ping_receives_exactly_one_pong(accounts, connect):
    peer = joined(connect, accounts.create().client)
    peer.ws.ping(b"client-liveness")
    frame = peer.frame()
    assert frame.opcode == websocket.ABNF.OPCODE_PONG
    assert frame.data == b"client-liveness"
    peer.silent()
