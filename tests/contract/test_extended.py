"""Language-independent extended P2S contract on real HTTP/WebSocket transports.

Negative assertions observe a finite deadline; they never claim permanent absence.
Readiness uses actual full snapshots or a delivered same-connection command.
"""
from contextlib import ExitStack
import json
import re
import struct
import time

import pytest
import websocket

from tests.contract.test_contract import assert_unauthenticated, json_message
from tests.support.client import HttpClient, StompClient, encode_frame

pytestmark = [pytest.mark.contract, pytest.mark.extended]
BINARY = "x-clipcascade-binary"
UPDATES = "x-clipcascade-recipient-updates"
TARGETS = "x-clipcascade-recipients"
LIMIT = "x-clipcascade-receive-limit"
MAX_SIZE = 2 ** 53 - 1


@pytest.fixture
def connections(accounts):
    with ExitStack() as stack:
        def connect(http, capabilities=None, *, subscribe=True, version="1.2"):
            client = StompClient(http, capabilities, version=version)
            stack.callback(client.close)
            if subscribe:
                client.subscribe(updates=False)
            return client
        yield connect


def snapshot(client, *, count=None, predicate=lambda _: True, after=None, timeout=5):
    deadline = time.monotonic() + timeout
    while True:
        frame = client.receive(max(0, deadline - time.monotonic()))
        assert frame.command == "MESSAGE"
        assert frame.headers["content-type"].startswith("application/json")
        value = json.loads(frame.body)
        assert value["_cc_control"] == "relay-recipients"
        assert value["version"] == 1 and value["format"] == "ccb1"
        assert isinstance(value["epoch"], str) and 1 <= len(value["epoch"]) <= 128
        assert type(value["revision"]) is int and 0 <= value["revision"] <= MAX_SIZE
        peers = value["recipients"]
        assert isinstance(peers, list)
        assert all(set(peer) == {"id", "binary"} and type(peer["binary"]) is bool
                   and re.fullmatch(r"[A-Za-z0-9_-]{1,128}", peer["id"]) for peer in peers)
        assert len({peer["id"] for peer in peers}) == len(peers)
        if after is not None:
            assert value["epoch"] == after["epoch"]
            assert value["revision"] > after["revision"]
        client.snapshots.append(value)
        if (count is None or len(peers) == count) and predicate(value):
            return value


def peers(value):
    return {peer["id"]: peer["binary"] for peer in value["recipients"]}


def lone_id(value):
    assert len(value["recipients"]) == 1
    return value["recipients"][0]["id"]


def new_id(before, after):
    difference = peers(after).keys() - peers(before).keys()
    assert len(difference) == 1
    return difference.pop()


def binary_frame(payload=b"\x00\xff\x80\x00", *, size=4, kind="files", encrypted=True, **extra):
    header = {"type": kind, "encrypted": encrypted,
              "metadata": {"contentSizeBytes": size}, **extra}
    raw = json.dumps(header, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    return b"CCB1" + struct.pack(">I", len(raw)) + raw + payload


def send_binary(client, body, targets=None):
    headers = {"destination": "/app/clipbinary", "content-type": "application/octet-stream"}
    if targets is not None:
        headers[TARGETS] = targets
    client.send("SEND", headers, body)


def assert_raw_quiet(client, timeout=0.5):
    with pytest.raises(TimeoutError):
        client.receive(timeout)


def assert_membership_unchanged(client, state, timeout=0.5):
    """Periodic full refresh is permitted; a new member or clipboard is not."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            current = snapshot(client, after=state, timeout=deadline - time.monotonic())
        except TimeoutError:
            return
        assert peers(current) == peers(state)
        state = current


def assert_no_clipboard_or_closed(client, timeout=0.5):
    deadline = time.monotonic() + timeout
    try:
        while time.monotonic() < deadline:
            frame = client.receive(deadline - time.monotonic())
            if frame.command == "MESSAGE":
                assert json.loads(frame.body).get("_cc_control") == "relay-recipients"
            else:
                assert frame.command == "ERROR"
    except (TimeoutError, ConnectionError, websocket.WebSocketConnectionClosedException):
        return


def ready_pair(accounts, connections, *, target_headers=None, version="1.2"):
    owner = accounts.create()
    sender = connections(owner.client, {UPDATES: "1", BINARY: "ccb1"}, version=version)
    initial = snapshot(sender, count=1)
    target = connections(accounts.login(owner.username, owner.password),
                         {UPDATES: "1", BINARY: "ccb1", **(target_headers or {})}, version=version)
    latest = snapshot(target, count=2)
    return owner, sender, target, lone_id(initial), new_id(initial, latest)


def test_discovery_authenticated_empty_and_ready_membership(accounts, base_url, connections):
    anonymous = HttpClient(base_url)
    try:
        assert_unauthenticated(anonymous.request("GET", "/clipbinary/recipients"))
    finally:
        anonymous.close()
    owner, outsider = accounts.create(), accounts.create()
    response = owner.client.request("GET", "/clipbinary/recipients")
    assert response.status_code == 200
    assert response.json() == {"format": "ccb1", "recipients": []}
    assert "no-store" in response.headers["Cache-Control"]
    client = connections(owner.client, {UPDATES: "1", BINARY: "ccb1"})
    state = snapshot(client, count=1)
    response = owner.client.request("GET", "/clipbinary/recipients")
    assert response.status_code == 200 and "no-store" in response.headers["Cache-Control"]
    assert response.json()["format"] == "ccb1"
    assert peers(response.json()) == peers(state)
    assert outsider.client.request("GET", "/clipbinary/recipients").json()["recipients"] == []


@pytest.mark.parametrize("value,enabled", [(None, False), ("ccb1", True), ("CCB1", False),
                                           ("ccb2", False), ("", False), (" ccb1", False),
                                           ("ccb1,ccb2", False)])
def test_binary_capability_exact_value(accounts, connections, value, enabled):
    owner = accounts.create()
    observer = connections(owner.client, {UPDATES: "1"})
    before = snapshot(observer, count=1)
    headers = {} if value is None else {BINARY: value}
    candidate = connections(accounts.login(owner.username, owner.password), headers)
    after = snapshot(observer, count=2, after=before)
    assert peers(after)[new_id(before, after)] is enabled
    # Binary support alone never opts a legacy client into control messages.
    assert_raw_quiet(candidate)


@pytest.mark.parametrize("value,enabled", [(None, False), ("1", True), ("0", False),
                                           ("true", False), ("2", False), (" 1", False)])
def test_recipient_updates_explicit_exact_opt_in(accounts, connections, value, enabled):
    owner = accounts.create()
    observer = connections(owner.client, {UPDATES: "1"})
    before = snapshot(observer, count=1)
    headers = {BINARY: "ccb1"}
    if value is not None:
        headers[UPDATES] = value
    candidate = connections(accounts.login(owner.username, owner.password), headers)
    after = snapshot(observer, count=2, after=before)
    if enabled:
        assert peers(snapshot(candidate, count=2)) == peers(after)
    else:
        assert_raw_quiet(candidate)


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
@pytest.mark.parametrize("first,second,enabled", [("ccb1", "ccb2", True), ("ccb2", "ccb1", False)])
def test_first_duplicate_capability_header_wins(accounts, connections, version, first, second, enabled):
    owner = accounts.create()
    observer = connections(owner.client, {UPDATES: "1"}, version=version)
    before = snapshot(observer, count=1)
    candidate = connections(accounts.login(owner.username, owner.password),
                            [(BINARY, first), (BINARY, second), (UPDATES, "0"), (UPDATES, "1")],
                            version=version)
    after = snapshot(observer, count=2, after=before)
    assert peers(after)[new_id(before, after)] is enabled
    assert_raw_quiet(candidate)


def test_updates_follow_subscription_lifecycle_and_isolate_users(accounts, connections):
    owner, outsider = accounts.create(), accounts.create()
    observer = connections(owner.client, {UPDATES: "1"})
    state = snapshot(observer, count=1)
    other = connections(outsider.client, {UPDATES: "1"})
    other_state = snapshot(other, count=1)
    candidate = connections(accounts.login(owner.username, owner.password), {BINARY: "ccb1"}, subscribe=False)
    assert_membership_unchanged(observer, state)  # CONNECT is not receive readiness.
    candidate.subscribe(updates=False)
    joined = snapshot(observer, count=2, after=state)
    candidate_id = new_id(state, joined)
    assert peers(joined)[candidate_id]
    candidate.send("SUBSCRIBE", {"id": "second", "destination": "/user/queue/cliptext", "ack": "auto"})
    second = snapshot(observer, count=2, after=joined)
    assert peers(second) == peers(joined)
    candidate.send("UNSUBSCRIBE", {"id": "clipboard"})
    # An echo proves the first unsubscribe was processed; the second remains ready.
    candidate.send_json({"payload": "remaining subscription"})
    assert json.loads(candidate.message().body)["payload"] == "remaining subscription"
    assert json_message(observer)["payload"] == "remaining subscription"
    candidate.send("UNSUBSCRIBE", {"id": "second"})
    left = snapshot(observer, count=1, after=second)
    assert candidate_id not in peers(left)
    candidate.subscribe(updates=False)
    restored = snapshot(observer, count=2, after=left)
    assert peers(restored) == peers(joined)
    candidate.close()
    disconnected = snapshot(observer, count=1, after=restored)
    replacement = connections(accounts.login(owner.username, owner.password), {BINARY: "ccb1"})
    rejoined = snapshot(observer, count=2, after=disconnected)
    assert new_id(disconnected, rejoined) != candidate_id
    assert candidate_id not in peers(rejoined)
    assert lone_id(other_state) not in peers(rejoined)
    assert_membership_unchanged(other, other_state)
    assert_raw_quiet(replacement)


@pytest.mark.parametrize("include_self,no_echo", [(False, False), (True, False), (True, True)])
def test_targeted_json_same_user_deduplicates_and_preserves_legacy_targets(accounts, connections,
                                                                         include_self, no_echo):
    owner, outsider = accounts.create(), accounts.create()
    sender = connections(owner.client, {UPDATES: "1", BINARY: "ccb1", LIMIT: "0",
                                        "x-clipcascade-no-self-echo": str(no_echo).lower()})
    first = snapshot(sender, count=1)
    sender_id = lone_id(first)
    target = connections(accounts.login(owner.username, owner.password), {UPDATES: "1"})
    second = snapshot(target, count=2)
    target_id = new_id(first, second)
    omitted = connections(accounts.login(owner.username, owner.password), {UPDATES: "1", BINARY: "ccb1"})
    snapshot(omitted, count=3)
    other = connections(outsider.client, {UPDATES: "1"})
    other_id = lone_id(snapshot(other, count=1))
    requested = [target_id, target_id, other_id, "unknown-target"]
    if include_self:
        requested.append(sender_id)
    message = {"payload": "addressed 🌍\u0000", "type": "text", "metadata": {"contentSizeBytes": 10}}
    sender.send_json(message, {TARGETS: ",".join(requested)})
    assert json_message(target) == message
    if include_self and not no_echo:
        assert json_message(sender) == message  # Sender still bypasses its receive limit.
    else:
        sender.assert_quiet()
    target.assert_quiet()
    omitted.assert_quiet()
    other.assert_quiet()


@pytest.mark.parametrize("binary", [False, True])
def test_numeric_target_aliases_reject_the_whole_publication(accounts, connections, binary):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    parts = target_id.rsplit("-", 1)
    aliases = ["-".join(parts[:-1] + [prefix + parts[-1]]) for prefix in ("+", "+0")]
    assert all(alias != target_id for alias in aliases)
    requested = ",".join([target_id, *aliases])
    if binary:
        send_binary(sender, binary_frame(b"alias"), requested)
    else:
        sender.send_json({"payload": "alias", "type": "text"}, {TARGETS: requested})
    # '+' is invalid target-list syntax. Even the exact ID alongside it must
    # receive nothing; the protocol may report ERROR and close the sender.
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


@pytest.mark.parametrize("binary", [False, True])
@pytest.mark.parametrize("capability", [None, "ccb2"])
def test_target_header_requires_declared_sender_capability(accounts, connections, binary, capability):
    owner = accounts.create()
    target = connections(owner.client, {UPDATES: "1", BINARY: "ccb1"})
    target_id = lone_id(snapshot(target, count=1))
    sender = connections(accounts.login(owner.username, owner.password),
                         {} if capability is None else {BINARY: capability})
    snapshot(target, count=2)
    if binary:
        send_binary(sender, binary_frame(), target_id)
    else:
        sender.send_json({"payload": "unauthorized target"}, {TARGETS: target_id})
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


@pytest.mark.parametrize("suffix", ["", ",", "contains space", "colon:id", "x" * 129,
                                    ",".join(["duplicate"] * 256)],
                         ids=["empty-entry", "comma", "space", "colon", "long-id", "257-ids"])
def test_invalid_target_list_rejects_whole_publish(accounts, connections, suffix):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    # A valid target followed by an invalid entry must not be partially delivered.
    send_binary(sender, binary_frame(), target_id + "," + suffix)
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


def test_ccb1_requires_nonempty_targets(accounts, connections):
    _, sender, target, _, _ = ready_pair(accounts, connections)
    send_binary(sender, binary_frame())
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


@pytest.mark.parametrize("limit,size,delivers", [(None, 4, True), ("0", 0, True), ("0", 1, False),
                                                ("3", 4, False), ("4", 4, True),
                                                ("unlimited", MAX_SIZE, True),
                                                (str(MAX_SIZE), MAX_SIZE, True),
                                                (str(MAX_SIZE + 1), 4, True), ("invalid", 4, True)])
def test_binary_receive_limit_uses_declared_content_bytes(accounts, connections, limit, size, delivers):
    headers = {} if limit is None else {LIMIT: limit}
    _, sender, target, sender_id, target_id = ready_pair(accounts, connections, target_headers=headers)
    # Wire/payload size is deliberately different from declared plaintext content size.
    body = binary_frame(b"\x00\xff" * 100, size=size)
    send_binary(sender, body, ",".join([target_id, target_id, sender_id]))
    if delivers:
        frame = target.message()
        assert frame.body == body
        assert frame.headers["content-type"] == "application/octet-stream"
    else:
        target.assert_quiet()
    target.assert_quiet()
    sender.assert_quiet()  # CCB1 never echoes, regardless of no-self-echo.


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
def test_binary_independent_frames_split_coalesced_and_opaque(accounts, connections, version):
    _, sender, target, _, target_id = ready_pair(accounts, connections, version=version)
    bodies = [binary_frame(b"", size=0, kind="text", encrypted=False),
              binary_frame(bytes(range(256)), size=1, kind="image", encrypted=False,
                           custom={"unicode": "🌍\u0000", "opaque": [True, 2 ** 100]}),
              binary_frame(b"CCB1\x00\xff\x80\x00", size=MAX_SIZE, kind="files")]
    frames = [encode_frame("SEND", {"destination": "/app/clipbinary", TARGETS: target_id,
                                   "content-type": "application/octet-stream"}, body, version=version)
              for body in bodies]
    stream = b"\n" + b"".join(frames)
    split = stream.index(b"CCB1") + 6  # Across the length field, not a character boundary.
    sender.ws.send_binary(stream[:split])
    sender.ws.send_binary(stream[split:split + 1])
    sender.ws.send_binary(stream[split + 1:])
    assert [target.message().body for _ in bodies] == bodies
    target.assert_quiet()
    sender.assert_quiet()


def invalid_envelope_cases():
    valid = {"type": "text", "encrypted": True, "metadata": {"contentSizeBytes": 1}}
    objects = [[], {}, {**valid, "type": "unknown"}, {**valid, "encrypted": "true"},
               {**valid, "metadata": None},
               *[{**valid, "metadata": {"contentSizeBytes": size}}
                 for size in [-1, MAX_SIZE + 1, 1.0, "1", True]],
               {**valid, "metadata": {"contentSizeBytes": 1, "isFragmented": True}}]
    for value in objects:
        raw = json.dumps(value).encode()
        yield b"CCB1" + struct.pack(">I", len(raw)) + raw + b"opaque"
    yield b"CCB0\x00\x00\x00\x02{}"
    yield b"CCB1\x00\x00\x00"
    yield b"CCB1\x00\x01\x00\x01"  # 65537 exceeds bounded header.
    yield b"CCB1\xff\xff\xff\xff"  # Unsigned length overflow must never allocate.
    yield b"CCB1\x00\x00\x00\x10{}"  # Truncated header.
    yield b"CCB1\x00\x00\x00\x01\xff"  # Non-UTF-8 envelope.


@pytest.mark.parametrize("body", list(invalid_envelope_cases()), ids=lambda body: body[:8].hex())
def test_invalid_ccb1_never_reaches_recipient(accounts, connections, body):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    send_binary(sender, body, target_id)
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


def test_stale_target_does_not_authorize_reconnected_or_unsubscribed_client(accounts, connections):
    owner, sender, target, _, old_id = ready_pair(accounts, connections)
    state = snapshot(sender, count=2)
    target.send("UNSUBSCRIBE", {"id": "clipboard"})
    left = snapshot(sender, count=1, after=state)
    send_binary(sender, binary_frame(), old_id)
    target.assert_quiet()  # A previously admitted control frame may still arrive.
    target.close()
    replacement = connections(accounts.login(owner.username, owner.password), {UPDATES: "1", BINARY: "ccb1"})
    joined = snapshot(replacement, count=2)
    replacement_id = new_id(left, joined)
    assert replacement_id != old_id
    send_binary(sender, binary_frame(b"stale"), old_id)
    body = binary_frame(b"current")
    send_binary(sender, body, replacement_id)
    assert replacement.message().body == body
    replacement.assert_quiet()
    sender.assert_quiet()


def test_logout_removes_only_revoked_login_from_updates(accounts, connections):
    owner, sender, target, sender_id, target_id = ready_pair(accounts, connections)
    state = snapshot(sender, count=2)
    response = owner.client.request("POST", "/logout")
    assert response.status_code == 302
    sender.assert_closed()
    remaining = snapshot(target, count=1)
    assert peers(remaining) == {target_id: True}
    assert remaining["revision"] > state["revision"]
    assert sender_id not in peers(remaining)
    target.send_json({"payload": "revoked target", "type": "text"}, {TARGETS: sender_id})
    target.assert_quiet()


def test_full_snapshot_refreshes_without_clipboard_traffic(accounts, connections):
    owner = accounts.create()
    observer = connections(owner.client, {UPDATES: "1", BINARY: "ccb1"})
    before = snapshot(observer, count=1)
    # Wait for an actual control message; elapsed time never counts as readiness.
    after = snapshot(observer, count=1, after=before, timeout=25)
    assert peers(after) == peers(before)


@pytest.mark.parametrize("length,delivers", [(65536, True), (65537, False)])
def test_ccb1_envelope_length_boundary_is_bytes(accounts, connections, length, delivers):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    header = json.dumps({"type": "text", "encrypted": False,
                         "metadata": {"contentSizeBytes": 0}, "unicode": "🌍"},
                        ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    # JSON whitespace is legal envelope content and counts toward the byte bound.
    header += b" " * (length - len(header))
    body = b"CCB1" + struct.pack(">I", length) + header
    send_binary(sender, body, target_id)
    if delivers:
        assert target.message().body == body
    else:
        target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


def test_ccb1_transport_limit_is_independent_of_declared_size(accounts, connections):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    # The profile's transport limit is 2 MiB including STOMP framing; size=0
    # cannot authorize a frame larger than the transport budget.
    body = binary_frame(b"\x00" * (2 * 1048576), size=0)
    try:
        send_binary(sender, body, target_id)
    except (ConnectionError, websocket.WebSocketConnectionClosedException):
        pass  # The peer may enforce its limit before this large write finishes.
    target.assert_quiet()
    sender.assert_closed()
    # The receiving connection remains healthy after the oversized sender closes.
    target.send_json({"payload": "survived transport rejection"})
    assert json_message(target)["payload"] == "survived transport rejection"


@pytest.mark.parametrize("binary", [False, True])
def test_declared_binary_sender_does_not_need_receive_subscription(accounts, connections, binary):
    owner = accounts.create()
    target = connections(owner.client, {UPDATES: "1", BINARY: "ccb1"})
    target_id = lone_id(snapshot(target, count=1))
    sender = connections(accounts.login(owner.username, owner.password),
                         {UPDATES: "1", BINARY: "ccb1"}, subscribe=False)
    if binary:
        body = binary_frame(b"sender is not receiving")
        send_binary(sender, body, target_id)
        assert target.message().body == body
    else:
        sender.send_json({"payload": "sender is not receiving"}, {TARGETS: target_id})
        assert json_message(target)["payload"] == "sender is not receiving"
    assert_raw_quiet(sender)


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
def test_first_duplicate_target_header_wins(accounts, connections, version):
    _, sender, target, sender_id, target_id = ready_pair(accounts, connections, version=version)
    body = binary_frame(b"first header only")
    sender.send("SEND", [("destination", "/app/clipbinary"),
                          ("content-type", "application/octet-stream"),
                          (TARGETS, target_id), (TARGETS, sender_id)], body)
    assert target.message().body == body
    target.assert_quiet()
    sender.assert_quiet()


def test_256_repeated_targets_deliver_once(accounts, connections):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    body = binary_frame(b"deduplicated")
    send_binary(sender, body, ",".join([target_id] * 256))
    assert target.message().body == body
    target.assert_quiet()
    sender.assert_quiet()


@pytest.mark.parametrize("unknown_count,delivers", [(253, True), (255, False)])
def test_target_header_byte_limit_separate_from_count_limit(accounts, connections, unknown_count, delivers):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    requested = ",".join([target_id, *(["x" * 128] * unknown_count)])
    assert (len(requested) <= 32768) is delivers
    assert unknown_count + 1 <= 256
    body = binary_frame(b"bounded recipient header")
    send_binary(sender, body, requested)
    if delivers:
        assert target.message().body == body
    else:
        target.assert_quiet()
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)


@pytest.mark.parametrize("key", ["\ud800", "\udc00"], ids=["high-surrogate", "low-surrogate"])
@pytest.mark.parametrize("location", ["root", "metadata"])
def test_ccb1_extra_surrogate_keys_preserve_original_bytes(accounts, connections, key, location):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    header = {"type": "text", "encrypted": False, "metadata": {"contentSizeBytes": 4}}
    fields = header if location == "root" else header["metadata"]
    fields[key] = {"extra": [1, True]}
    # Well-formed JSON.stringify also emits lone surrogates as ASCII escapes.
    raw = json.dumps(header, ensure_ascii=True, separators=(",", ":")).encode("utf-8")
    body = b"CCB1" + struct.pack(">I", len(raw)) + raw + b"\x00\xff\x80\x00"
    send_binary(sender, body, target_id)
    assert target.message().body == body
    target.assert_quiet()
    sender.assert_quiet()
