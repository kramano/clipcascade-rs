"""Shared legacy network subset: identical wire actions and assertions on both servers."""
import json
import time
from urllib.parse import urlsplit, urlunsplit

import pytest
import websocket

from tests.support.client import HttpClient, digest, encode_frame
from tests.contract.test_contract import assert_unauthenticated, json_message

pytestmark = [pytest.mark.contract, pytest.mark.legacy]


def no_clipboard_or_closed(client, timeout=0.5):
    """A finite observation, not a claim about every possible late delivery."""
    deadline = time.monotonic() + timeout
    try:
        while time.monotonic() < deadline:
            frame = client.receive(deadline - time.monotonic())
            if frame.command == "MESSAGE":
                assert client.is_probe(json.loads(frame.body)), "Unauthorized clipboard delivery"
            else:
                assert frame.command == "ERROR"
    except (TimeoutError, ConnectionError, websocket.WebSocketConnectionClosedException):
        return


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
def test_versions_delivery_isolation_and_order(accounts, legacy_sockets, version):
    owner, outsider = accounts.create(), accounts.create()
    sender = legacy_sockets(owner.client, version=version)
    receiver = legacy_sockets(accounts.login(owner.username, owner.password), version=version)
    isolated = legacy_sockets(outsider.client, version=version)
    messages = [
        {"payload": "Привет 🌍\n\u0000", "type": "text", "metadata": {"custom": [1, "x"]}},
        {"payload": "", "type": "text", "metadata": None},
        *[{"payload": str(i), "type": "text", "metadata": {"index": i}} for i in range(8)],
    ]
    for message in messages:
        sender.send_json(message)
    assert [json_message(sender) for _ in messages] == messages
    assert [json_message(receiver) for _ in messages] == messages
    isolated.assert_quiet()


@pytest.mark.parametrize("accept,version,command", [
    ("1.0,1.1,1.2", "1.2", "CONNECT"),
    ("1.0,1.1", "1.1", "STOMP"),
    ("1.0", "1.0", "CONNECT"),
])
def test_version_negotiation(accounts, legacy_sockets, accept, version, command):
    client = legacy_sockets(accounts.create().client, version=version,
                            accept_version=accept, connect_command=command)
    client.send_json({"payload": "negotiated"})
    assert json_message(client)["payload"] == "negotiated"


def test_websocket_without_subprotocol_offer(accounts, legacy_sockets):
    client = legacy_sockets(accounts.create().client, subprotocols=[])
    client.send_json({"payload": "native transport without subprotocol"})
    assert json_message(client)["payload"] == "native transport without subprotocol"


@pytest.mark.parametrize("kind", ["absent", "null"])
def test_default_type_and_metadata(accounts, legacy_sockets, kind):
    sender = legacy_sockets(accounts.create().client)
    message = {"payload": ""}
    if kind == "null":
        message.update(type=None, metadata=None)
    sender.send_json(message)
    assert json_message(sender) == {"payload": "", "type": "text", "metadata": None}


def test_no_self_echo_exact_option(accounts, legacy_sockets):
    owner = accounts.create()
    sender = legacy_sockets(owner.client, {"x-clipcascade-no-self-echo": "true"})
    receiver = legacy_sockets(accounts.login(owner.username, owner.password))
    sender.send_json({"payload": "one way"})
    assert json_message(receiver)["payload"] == "one way"
    sender.assert_quiet()


@pytest.mark.parametrize("option", ["false", "TRUE", "1"])
def test_other_echo_option_values_keep_echo(accounts, legacy_sockets, option):
    sender = legacy_sockets(accounts.create().client, {"x-clipcascade-no-self-echo": option})
    sender.send_json({"payload": "echo"})
    assert json_message(sender)["payload"] == "echo"


@pytest.mark.parametrize("limit,size,delivers", [
    ("0", 0, True), ("0", 1, False), ("3", 4, False), ("4", 4, True),
    ("0004", 4, True), ("unlimited", 9007199254740991, True),
    ("9007199254740991", 9007199254740991, True),
    ("9007199254740992", 5, True), ("-1", 5, True), ("+1", 5, True),
    ("1.0", 5, True), (" 1", 5, True), ("UNLIMITED", 5, True),
])
def test_receive_limits_and_sender_exception(accounts, legacy_sockets, limit, size, delivers):
    owner = accounts.create()
    sender = legacy_sockets(owner.client, {"x-clipcascade-receive-limit": "0"})
    target = legacy_sockets(accounts.login(owner.username, owner.password),
                            {"x-clipcascade-receive-limit": limit})
    message = {"payload": "size is metadata, not payload bytes", "type": "text",
               "metadata": {"contentSizeBytes": size}}
    sender.send_json(message)
    assert json_message(sender) == message
    if delivers:
        assert json_message(target) == message
    else:
        target.assert_quiet()


@pytest.mark.parametrize("size", [None, -1, 9007199254740992, "4", 4.0, True,
                                  {"$serde_json::private::Number": "1"}])
def test_unknown_content_size_does_not_filter(accounts, legacy_sockets, size):
    owner = accounts.create()
    sender = legacy_sockets(owner.client)
    target = legacy_sockets(accounts.login(owner.username, owner.password),
                            {"x-clipcascade-receive-limit": "0"})
    message = {"payload": "unknown size", "type": "text", "metadata": {"contentSizeBytes": size}}
    sender.send_json(message)
    assert json_message(sender) == message
    assert json_message(target) == message


def test_arbitrary_metadata_preserves_objects_and_large_integers(accounts, legacy_sockets):
    sender = legacy_sockets(accounts.create().client)
    message = {"payload": "opaque metadata", "type": "text", "metadata": {
        "nested": {"$serde_json::private::Number": "-2"},
        "huge": 340282366920938463463374607431768211455,
        "array": [None, True, {"$serde_json::private::Number": "4.5"}],
    }}
    sender.send_json(message)
    assert json_message(sender) == message


@pytest.mark.parametrize("version,newline", [("1.0", "\n"), ("1.1", "\n"), ("1.2", "\r\n")])
def test_partial_multiple_frames_utf8_bytes_and_heartbeats(accounts, legacy_sockets, version, newline):
    sender = legacy_sockets(accounts.create().client, version=version)
    messages = [{"payload": f"{i} 🌍\u0000 конец", "type": "text"} for i in range(6)]
    frames = [encode_frame("SEND", {"destination": "/app/cliptext", "content-type": "application/json"},
                           json.dumps(value, ensure_ascii=False).encode(), version=version, newline=newline)
              for value in messages]
    # Independent split points include a command, header and middle of a UTF-8 sequence.
    first = frames[0]
    split = first.index("🌍".encode()) + 2
    for part in [b"\n", first[:3], first[3:17], first[17:split], first[split:], b"\n" + b"".join(frames[1:])]:
        sender.ws.send_binary(part)
    assert [json_message(sender)["payload"] for _ in messages] == [m["payload"] for m in messages]


def test_negotiated_server_heartbeat(accounts, legacy_sockets):
    client = legacy_sockets(accounts.create().client, {"heart-beat": "0,10"})
    assert client.connected.headers["heart-beat"] == "20000,0"
    # Java's scheduled broker scan may require two 20s ticks after the last
    # application message. 45s is a positive observation bound, not a sleep.
    client.ws.settimeout(45)
    opcode, chunk = client.ws.recv_data()
    assert opcode in (websocket.ABNF.OPCODE_TEXT, websocket.ABNF.OPCODE_BINARY)
    assert chunk in (b"\n", "\n")
    client.send_json({"payload": "after heartbeat"})
    assert json_message(client)["payload"] == "after heartbeat"


def test_first_duplicate_headers_and_no_length(accounts, legacy_sockets):
    sender = legacy_sockets(accounts.create().client)
    # Deliberately not produced by the driver's encoder: first header must win.
    sender.ws.send_binary(b'SEND\ndestination:/app/cliptext\ndestination:/queue/forbidden\n'
                          b'content-type:application/json\nx-test:a\\cb\\nline\\\\tail\n\n'
                          b'{"payload":"first header"}\x00')
    assert json_message(sender)["payload"] == "first header"


@pytest.mark.parametrize("version", ["1.1", "1.2"])
def test_escaped_subscription_id_roundtrip(accounts, legacy_sockets, version):
    sender = legacy_sockets(accounts.create().client, version=version)
    sender.send("UNSUBSCRIBE", {"id": "clipboard"})
    subscription_id = "clip:board\\tail\nline"
    sender.send("SUBSCRIBE", {"id": subscription_id, "destination": "/user/queue/cliptext", "ack": "auto"})
    sender.send_json({"payload": "escaped subscription"})
    frame = sender.message()
    assert frame.headers["subscription"] == subscription_id
    assert json.loads(frame.body)["payload"] == "escaped subscription"


def test_unsubscribe_and_subscription_id_reuse(accounts, legacy_sockets):
    owner = accounts.create()
    sender = legacy_sockets(owner.client)
    target = legacy_sockets(accounts.login(owner.username, owner.password))
    target.send("UNSUBSCRIBE", {"id": "clipboard"})
    # A SEND on this same ordered connection is a processing barrier for UNSUBSCRIBE.
    target.send_json({"payload": "unsubscribed barrier"})
    assert json_message(sender)["payload"] == "unsubscribed barrier"
    target.assert_quiet()
    target.send("SUBSCRIBE", {"id": "clipboard", "destination": "/user/queue/cliptext", "ack": "auto"})
    target.send_json({"payload": "subscribed again"})
    assert json_message(sender)["payload"] == "subscribed again"
    assert json_message(target)["payload"] == "subscribed again"


def test_multiple_subscription_ids(accounts, legacy_sockets):
    target = legacy_sockets(accounts.create().client)
    target.send("SUBSCRIBE", {"id": "second", "destination": "/user/queue/cliptext", "ack": "auto"})
    target.send_json({"payload": "both subscriptions"})
    frames = [target.message(), target.message()]
    assert {frame.headers["subscription"] for frame in frames} == {"clipboard", "second"}
    assert [json.loads(frame.body)["payload"] for frame in frames] == ["both subscriptions"] * 2
    target.send("UNSUBSCRIBE", {"id": "second"})
    target.send_json({"payload": "remaining subscription"})
    assert json_message(target)["payload"] == "remaining subscription"
    target.assert_quiet()


@pytest.mark.parametrize("command", ["SEND", "SUBSCRIBE"])
@pytest.mark.parametrize("destination", ["/queue/cliptext", "/user/{username}/queue/cliptext", "/topic/cliptext"])
def test_forbidden_destinations(accounts, legacy_sockets, command, destination):
    actor_account, victim_account = accounts.create(), accounts.create()
    actor = legacy_sockets(actor_account.client)
    victim = legacy_sockets(victim_account.client)
    actor.send(command, {"destination": destination.format(username=victim_account.username),
                         "id": "forbidden", "content-type": "application/json"},
               b'{"payload":"injected"}' if command == "SEND" else b"")
    # If kept open, a later valid echo on the actor's ordered stream confirms
    # the forbidden command was already handled. ERROR/close is also a refusal.
    try:
        actor.send_json({"payload": "actor barrier"})
        deadline = time.monotonic() + 5
        while True:
            frame = actor.receive(max(0, deadline - time.monotonic()))
            if frame.command == "ERROR":
                break
            assert frame.command == "MESSAGE"
            value = json.loads(frame.body)
            if actor.is_probe(value):
                continue
            assert value["payload"] == "actor barrier"
            break
    except (ConnectionError, websocket.WebSocketConnectionClosedException):
        pass
    victim.send_json({"payload": "private"})
    assert json_message(victim)["payload"] == "private"
    victim.assert_quiet()
    no_clipboard_or_closed(actor)


def test_logout_revokes_only_one_login(accounts, legacy_sockets):
    owner = accounts.create()
    sibling_http = accounts.login(owner.username, owner.password)
    current = legacy_sockets(owner.client)
    same_login = legacy_sockets(owner.client)
    sibling = legacy_sockets(sibling_http)
    assert owner.client.request("POST", "/logout").status_code == 302
    current.assert_closed()
    same_login.assert_closed()
    assert_unauthenticated(owner.client.request("GET", "/whoami"))
    sibling.send_json({"payload": "still active"})
    assert json_message(sibling)["payload"] == "still active"


@pytest.mark.parametrize("mutation", ["self-password", "admin-password", "delete"])
def test_account_revocation_closes_all_logins(accounts, legacy_sockets, admin, mutation):
    owner, outsider = accounts.create(), accounts.create()
    sibling_http = accounts.login(owner.username, owner.password)
    current, sibling = legacy_sockets(owner.client), legacy_sockets(sibling_http)
    unrelated = legacy_sockets(outsider.client)
    replacement = owner.password + "new"
    if mutation == "delete":
        accounts.delete(owner)
    elif mutation == "self-password":
        assert owner.client.request("PUT", "/update-password", json={"newPassword": digest(replacement)}).status_code == 200
    else:
        assert admin.request("PUT", "/admin/update-user-password", json={
            "username": owner.username, "newPassword": digest(replacement)}).status_code == 200
    current.assert_closed()
    sibling.assert_closed()
    assert_unauthenticated(owner.client.request("GET", "/whoami"))
    assert_unauthenticated(sibling_http.request("GET", "/whoami"))
    unrelated.send_json({"payload": "unrelated survives"})
    assert json_message(unrelated)["payload"] == "unrelated survives"
    if mutation != "delete":
        fresh = legacy_sockets(accounts.login(owner.username, replacement))
        fresh.send_json({"payload": "new password"})
        assert json_message(fresh)["payload"] == "new password"


@pytest.mark.parametrize("revoked", [False, True])
def test_anonymous_and_revoked_cookie_cannot_upgrade(accounts, base_url, revoked):
    client = HttpClient(base_url)
    try:
        if revoked:
            owner = accounts.create()
            client.login(owner.username, owner.password)
            saved_cookie = client.websocket_cookie()
            assert client.request("POST", "/logout").status_code == 302
        else:
            saved_cookie = ""
        parts = urlsplit(base_url)
        url = urlunsplit(("ws", parts.netloc, "/clipsocket", "", ""))
        try:
            ws = websocket.create_connection(url, cookie=saved_cookie, timeout=3,
                                              subprotocols=["v12.stomp"], http_no_proxy=[parts.hostname],
                                              redirect_limit=0)
        except websocket.WebSocketBadStatusException as error:
            assert error.status_code in (401, 403)
        else:
            try:
                assert ws.getstatus() == 302, "Anonymous/revoked cookie upgraded successfully"
                assert urlsplit(ws.getheaders()["location"]).path == "/login"
            finally:
                # A redirect never upgraded the transport; do not send a WS
                # Close frame into an ordinary HTTP connection during cleanup.
                ws.shutdown()
    finally:
        client.close()


def test_disconnect_receipt(accounts, legacy_sockets):
    client = legacy_sockets(accounts.create().client)
    client.send("DISCONNECT", {"receipt": "finished"})
    frame = client.receive()
    assert frame.command == "RECEIPT"
    assert frame.headers["receipt-id"] == "finished"
    # STOMP graceful shutdown tells the client to close after its receipt.
    client.close()


def test_client_identity_headers_cannot_change_principal(accounts, legacy_sockets):
    owner, victim = accounts.create(), accounts.create()
    sender = legacy_sockets(owner.client, {"login": victim.username, "passcode": victim.password,
                                           "user_id": victim.username, "login_valid": "true"})
    sibling = legacy_sockets(accounts.login(owner.username, owner.password))
    isolated = legacy_sockets(victim.client)
    sender.send_json({"payload": "authenticated owner"}, {"user_id": victim.username,
                                                         "login_valid": "true"})
    assert json_message(sender)["payload"] == "authenticated owner"
    assert json_message(sibling)["payload"] == "authenticated owner"
    isolated.assert_quiet()


def test_logout_between_upgrade_and_connect(accounts):
    owner = accounts.create()
    parts = urlsplit(owner.client.base_url)
    url = urlunsplit(("ws", parts.netloc, "/clipsocket", "", ""))
    ws = websocket.create_connection(url, cookie=owner.client.websocket_cookie(), timeout=5,
                                      subprotocols=["v12.stomp"], http_no_proxy=[parts.hostname])
    try:
        assert owner.client.request("POST", "/logout").status_code == 302
        try:
            ws.send_binary(encode_frame("CONNECT", {"accept-version": "1.2", "host": parts.hostname}))
            opcode, _ = ws.recv_data()
            assert opcode == websocket.ABNF.OPCODE_CLOSE
        except websocket.WebSocketConnectionClosedException:
            pass
    finally:
        ws.close()
