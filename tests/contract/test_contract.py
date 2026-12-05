import json
import struct
import time
from urllib.parse import urlsplit

import pytest
import websocket

from tests.support.client import HttpClient, digest, encode_frame

pytestmark = pytest.mark.contract


def assert_unauthenticated(response):
    assert response.status_code == 302
    assert urlsplit(response.headers["Location"]).path == "/login"


def json_message(socket):
    frame = socket.message()
    assert frame.headers["content-type"].startswith("application/json")
    assert frame.headers["subscription"] == "clipboard"
    return json.loads(frame.body)


@pytest.mark.http
@pytest.mark.parametrize("path,body", [("/health", "OK"), ("/ping", "pong")])
def test_public_liveness(base_url, path, body):
    client = HttpClient(base_url)
    try:
        response = client.request("GET", path)
        assert response.status_code == 200
        assert response.text == body
    finally:
        client.close()


@pytest.mark.http
@pytest.mark.parametrize("path", ["/whoami", "/validate-session", "/csrf-token", "/server-mode",
                                  "/stun-url", "/max-size", "/max-message-size", "/"])
def test_anonymous_cannot_read_private_routes(base_url, path):
    client = HttpClient(base_url)
    try:
        assert_unauthenticated(client.request("GET", path))
    finally:
        client.close()


@pytest.mark.http
def test_login_identity_and_metadata(accounts):
    account = accounts.create()
    http = account.client
    assert http.request("GET", "/whoami").json() == {"username": account.username, "role": "USER"}
    assert http.request("GET", "/validate-session").text == "OK"
    assert http.request("GET", "/server-mode").json() == {"mode": "P2S"}
    assert http.request("GET", "/stun-url").json() == {"url": ""}
    size = http.request("GET", "/max-size").json()["maxsize"]
    assert isinstance(size, int) and size == 1048576
    assert http.request("GET", "/max-message-size").json()["maxmessagesize"] == int(size / 1048576 * 100) / 100


@pytest.mark.http
def test_wrong_password_does_not_authenticate(accounts, base_url):
    account = accounts.create()
    client = HttpClient(base_url)
    try:
        client.login(account.username, account.password + "wrong", success=False)
        assert_unauthenticated(client.request("GET", "/whoami"))
    finally:
        client.close()


@pytest.mark.http
@pytest.mark.parametrize("invalid_token", [None, "invalid"])
def test_csrf_required_without_changing_password(accounts, invalid_token):
    account = accounts.create()
    headers = {} if invalid_token is None else {account.client.csrf["headerName"]: invalid_token}
    response = account.client.request("PUT", "/update-password", csrf=False, headers=headers,
                                      json={"newPassword": digest("must-not-be-installed")})
    assert response.status_code == 403
    # Prove the forbidden mutation had no effect.
    assert account.client.request("GET", "/validate-session").text == "OK"
    accounts.login(account.username, account.password)


@pytest.mark.http
def test_user_cannot_change_another_account(accounts):
    actor, victim = accounts.create(), accounts.create()
    response = actor.client.request("PUT", "/admin/update-user-password", json={
        "username": victim.username, "newPassword": digest("must-not-be-installed"),
    })
    # Existing API returns 400 for this role check, rather than 403.
    assert response.status_code == 400
    assert response.text == "Forbidden"
    assert actor.client.request("GET", "/validate-session").text == "OK"
    assert victim.client.request("GET", "/validate-session").text == "OK"
    accounts.login(victim.username, victim.password)


def test_legacy_echo_and_user_isolation(accounts, sockets):
    owner, outsider = accounts.create(), accounts.create()
    sender = sockets(owner.client, legacy=True)
    receiver = sockets(accounts.login(owner.username, owner.password))
    isolated = sockets(outsider.client)
    message = {"payload": "Привет 🌍\n\u0000", "type": "text", "metadata": {"custom": [1, "x"]}}
    sender.send_json(message)
    assert json_message(sender) == message
    assert json_message(receiver) == message
    isolated.assert_quiet()


@pytest.mark.parametrize("kind", ["absent", "null"])
def test_default_text_type(accounts, sockets, kind):
    sender = sockets(accounts.create().client)
    message = {"payload": ""}
    if kind == "null":
        message["type"] = None
    sender.send_json(message)
    assert json_message(sender) == {"payload": "", "type": "text", "metadata": None}


def test_no_self_echo(accounts, sockets):
    owner = accounts.create()
    sender = sockets(owner.client, {"x-clipcascade-no-self-echo": "true"})
    receiver = sockets(accounts.login(owner.username, owner.password))
    sender.send_json({"payload": "one way", "type": "text"})
    assert json_message(receiver)["payload"] == "one way"
    sender.assert_quiet()


def test_receive_limit_preserves_sender_echo(accounts, sockets):
    owner = accounts.create()
    sender = sockets(owner.client, {"x-clipcascade-receive-limit": "1"})
    small = sockets(accounts.login(owner.username, owner.password), {"x-clipcascade-receive-limit": "3"})
    large = sockets(accounts.login(owner.username, owner.password), {"x-clipcascade-receive-limit": "4"})
    message = {"payload": "four", "type": "text", "metadata": {"contentSizeBytes": 4}}
    sender.send_json(message)
    assert json_message(sender) == message
    assert json_message(large) == message
    small.assert_quiet()


def test_stream_boundaries_and_order(accounts, sockets):
    sender = sockets(accounts.create().client)
    frames = [encode_frame("SEND", {"destination": "/app/cliptext", "content-type": "application/json"},
                           json.dumps({"payload": str(i), "type": "text"}).encode()) for i in range(12)]
    stream = b"\n" + b"".join(frames)
    # Split a STOMP header and combine multiple frames in one WebSocket message.
    sender.ws.send_binary(stream[:9])
    sender.ws.send_binary(stream[9:])
    assert [json_message(sender)["payload"] for _ in frames] == [str(i) for i in range(12)]


def test_binary_targeting_and_opaque_bytes(accounts, sockets):
    owner, outsider = accounts.create(), accounts.create()
    binary = {"x-clipcascade-binary": "ccb1"}
    sender = sockets(owner.client, binary)
    target = sockets(accounts.login(owner.username, owner.password), binary)
    other = sockets(outsider.client, binary)
    legacy = sockets(accounts.login(owner.username, owner.password))
    target_id = next(p["id"] for p in target.snapshots[0]["recipients"]
                     if p["id"] not in {x["id"] for x in sender.snapshots[0]["recipients"]})
    outsider_id = other.snapshots[0]["recipients"][0]["id"]
    discovery = owner.client.request("GET", "/clipbinary/recipients")
    assert discovery.status_code == 200
    assert "no-store" in discovery.headers["Cache-Control"]
    peers = discovery.json()
    assert peers["format"] == "ccb1"
    assert len(peers["recipients"]) == 3
    assert outsider_id not in {p["id"] for p in peers["recipients"]}
    assert {p["id"]: p["binary"] for p in peers["recipients"]}[target_id] is True
    header = json.dumps({"type": "files", "encrypted": True,
                         "metadata": {"contentSizeBytes": 4}}).encode()
    # Deliberately opaque ciphertext-like bytes; the relay must not decode them.
    body = b"CCB1" + struct.pack(">I", len(header)) + header + b"\x00\xff\x80\x00"
    ids = [p["id"] for p in peers["recipients"]] + [outsider_id]
    sender.send("SEND", {"destination": "/app/clipbinary", "content-type": "application/octet-stream",
                         "x-clipcascade-recipients": ",".join(ids)}, body)
    received = target.message()
    assert received.body == body
    assert received.headers["content-type"] == "application/octet-stream"
    sender.assert_quiet()
    legacy.assert_quiet()
    other.assert_quiet()


def test_logout_closes_only_current_login(accounts, sockets):
    owner = accounts.create()
    sibling_http = accounts.login(owner.username, owner.password)
    current, sibling = sockets(owner.client), sockets(sibling_http)
    response = owner.client.request("POST", "/logout")
    assert response.status_code == 302
    current.assert_closed()
    assert_unauthenticated(owner.client.request("GET", "/whoami"))
    assert sibling_http.request("GET", "/validate-session").text == "OK"
    sibling.send_json({"payload": "still active"})
    assert json_message(sibling)["payload"] == "still active"


def test_password_change_revokes_all_logins(accounts, sockets, base_url):
    owner = accounts.create()
    sibling_http = accounts.login(owner.username, owner.password)
    current, sibling = sockets(owner.client), sockets(sibling_http)
    replacement = owner.password + "new"
    response = owner.client.request("PUT", "/update-password", json={"newPassword": digest(replacement)})
    assert response.status_code == 200
    current.assert_closed()
    sibling.assert_closed()
    assert_unauthenticated(owner.client.request("GET", "/whoami"))
    assert_unauthenticated(sibling_http.request("GET", "/whoami"))
    old = HttpClient(base_url)
    try:
        old.login(owner.username, owner.password, success=False)
    finally:
        old.close()
    accounts.login(owner.username, replacement)


def assert_no_clipboard_or_closed(client):
    deadline = time.monotonic() + 0.5
    try:
        while time.monotonic() < deadline:
            frame = client.receive(deadline - time.monotonic())
            if frame.command == "MESSAGE":
                assert json.loads(frame.body).get("_cc_control") == "relay-recipients"
                continue
            assert frame.command == "ERROR"
    except (TimeoutError, ConnectionError, websocket.WebSocketConnectionClosedException):
        pass


@pytest.mark.parametrize("command", ["SEND", "SUBSCRIBE"])
def test_forbidden_direct_queue_access(accounts, sockets, command):
    actor = sockets(accounts.create().client)
    victim = sockets(accounts.create().client)
    victim_id = victim.snapshots[0]["recipients"][0]["id"]
    # Deliberately try Spring's resolved queue address: a server must reject
    # raw broker destinations even when an attacker knows the target ID.
    destination = "/queue/cliptext-user" + victim_id
    actor.send(command, {"destination": destination, "id": "forbidden", "content-type": "application/json"},
               json.dumps({"payload": "injected"}).encode() if command == "SEND" else b"")
    # If the server keeps the connection, a control update for a subsequent
    # valid subscription is a barrier: the earlier forbidden frame was processed.
    try:
        actor.send("SUBSCRIBE", {"id": "barrier", "destination": "/user/queue/cliptext", "ack": "auto"})
        frame = actor.receive()
        if frame.command == "MESSAGE":
            assert json.loads(frame.body)["_cc_control"] == "relay-recipients"
        else:
            assert frame.command == "ERROR"
    except (ConnectionError, websocket.WebSocketConnectionClosedException):
        pass
    victim.send_json({"payload": "private"})
    assert json_message(victim)["payload"] == "private"
    victim.assert_quiet()
    assert_no_clipboard_or_closed(actor)
