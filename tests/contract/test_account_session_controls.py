"""Account/session controls through the same public protocol on both servers."""
import os
from contextlib import closing
from urllib.parse import urlsplit, urlunsplit

import pytest
import websocket

from tests.support.client import HttpClient, encode_frame
from .test_contract import json_message
from .test_http_sessions import assert_active, assert_revoked

pytestmark = pytest.mark.contract

LOGOUTS = ["/logout-session", "/admin/logout-user-session", "/admin/logout-all-sessions"]


@pytest.fixture
def restore_admin(admin, request):
    """This module intentionally revokes the session-scoped administrator too."""
    yield
    if admin.request("GET", "/whoami").status_code != 200:
        admin.login(request.config.getoption("--admin-user"), os.environ["CC_TEST_ADMIN_PASSWORD"])


@pytest.mark.http
@pytest.mark.parametrize("path", LOGOUTS)
def test_logout_anonymous(base_url, path):
    with closing(HttpClient(base_url)) as client:
        response = client.request("DELETE", path, json={"username": "nobody"})
        assert response.status_code == 302
        assert urlsplit(response.headers["Location"]).path.split(";", 1)[0] == "/login"


@pytest.mark.http
@pytest.mark.parametrize("path", LOGOUTS)
@pytest.mark.parametrize("token", [None, "incorrect"])
def test_logout_csrf_has_no_effect(admin, accounts, path, token):
    owner = accounts.create()
    actor = owner.client if path == "/logout-session" else admin
    headers = {} if token is None else {"X-CSRF-TOKEN": token}
    response = actor.request("DELETE", path, csrf=False, headers=headers,
                             json={"username": owner.username})
    assert response.status_code == 403
    assert_active(owner.client)
    assert_active(admin)


@pytest.mark.http
@pytest.mark.parametrize("path", LOGOUTS[1:])
def test_user_cannot_admin_logout(accounts, path):
    actor, target = accounts.create(), accounts.create()
    response = actor.client.request("DELETE", path, json={"username": target.username})
    assert (response.status_code, response.text) == (403, "Forbidden")
    assert_active(actor.client)
    assert_active(target.client)


@pytest.mark.http
@pytest.mark.parametrize("payload, message", [({}, "Invalid username"),
    ({"username": None}, "Invalid username"), ({"username": ""}, "Invalid username"),
    ({"username": "   "}, "Invalid username"),
    ({"username": "contract_nonexistent"}, "User not found")])
def test_logout_invalid_target(admin, payload, message):
    response = admin.request("DELETE", LOGOUTS[1], json=payload)
    assert (response.status_code, response.text) == (400, message)
    assert_active(admin)


@pytest.mark.http
def test_logout_without_any_login(admin, accounts):
    owner = accounts.create(enabled=False)
    response = admin.request("DELETE", LOGOUTS[1], json={"username": owner.username})
    assert (response.status_code, response.text) == (200, f"No active sessions found for username: {owner.username}")


@pytest.mark.legacy
@pytest.mark.parametrize("path", LOGOUTS)
def test_logout_scope_cookies_sockets_and_fresh_login(admin, accounts, legacy_sockets, path, restore_admin):
    owner, outsider = accounts.create(), accounts.create()
    sibling = accounts.login(owner.username, owner.password)
    sockets = [legacy_sockets(owner.client), legacy_sockets(sibling)]
    unrelated = legacy_sockets(outsider.client)
    caller_socket = legacy_sockets(admin) if path == LOGOUTS[2] else None
    actor = owner.client if path == LOGOUTS[0] else admin
    response = actor.request("DELETE", path, json={"username": owner.username})
    expected = ("All users have been logged out of all active sessions." if path == LOGOUTS[2]
                else f"User '{owner.username}' has been logged out of all active sessions.")
    assert (response.status_code, response.text) == (200, expected)
    for client in sockets:
        client.assert_closed()
    assert_revoked(owner.client)
    assert_revoked(sibling)
    if path == LOGOUTS[2]:
        caller_socket.assert_closed()
        unrelated.assert_closed()
        assert_revoked(outsider.client)
        assert_revoked(admin)
    else:
        assert_active(outsider.client)
        assert_active(admin)
        unrelated.send_json({"payload": "survives"})
        assert json_message(unrelated)["payload"] == "survives"
    fresh = legacy_sockets(accounts.login(owner.username, owner.password))
    fresh.send_json({"payload": "fresh login"})
    assert json_message(fresh)["payload"] == "fresh login"


@pytest.mark.legacy
@pytest.mark.parametrize("path", LOGOUTS)
def test_logout_before_connect(admin, accounts, path, restore_admin):
    owner = accounts.create()
    parts = urlsplit(owner.client.base_url)
    url = urlunsplit(("ws", parts.netloc, "/clipsocket", "", ""))
    ws = websocket.create_connection(url, cookie=owner.client.websocket_cookie(), timeout=5,
                                    subprotocols=["v12.stomp"], http_no_proxy=[parts.hostname])
    try:
        actor = owner.client if path == LOGOUTS[0] else admin
        assert actor.request("DELETE", path, json={"username": owner.username}).status_code == 200
        try:
            ws.send_binary(encode_frame("CONNECT", {"accept-version": "1.2", "host": parts.hostname}))
            opcode, _ = ws.recv_data()
            assert opcode == websocket.ABNF.OPCODE_CLOSE
        except websocket.WebSocketConnectionClosedException:
            pass
    finally:
        ws.close()


@pytest.mark.http
@pytest.mark.parametrize("self_path", LOGOUTS[:2])
def test_admin_can_logout_self_and_repeat_target_logout(admin, accounts, restore_admin, self_path):
    owner = accounts.create()
    for _ in range(2):
        response = admin.request("DELETE", LOGOUTS[1], json={"username": owner.username})
        assert (response.status_code, response.text) == (200, f"User '{owner.username}' has been logged out of all active sessions.")
    name = admin.request("GET", "/whoami").json()["username"]
    response = admin.request("DELETE", self_path, json={"username": name})
    assert (response.status_code, response.text) == (200, f"User '{name}' has been logged out of all active sessions.")
    assert_revoked(admin)


@pytest.mark.http
@pytest.mark.parametrize("ordinary_logout", [False, True])
def test_no_sessions_after_http_invalidation(admin, accounts, ordinary_logout):
    owner = accounts.create()
    if ordinary_logout:
        assert owner.client.request("POST", "/logout").status_code == 302
    else:
        assert admin.request("DELETE", LOGOUTS[1], json={"username": owner.username}).status_code == 200
        assert_revoked(owner.client)
    response = admin.request("DELETE", LOGOUTS[1], json={"username": owner.username})
    assert (response.status_code, response.text) == (200, f"No active sessions found for username: {owner.username}")


STATUS = "/admin/toggle-user-status"
RENAME = "/admin/update-username"


@pytest.fixture
def rename_account(admin, base_url):
    """Track the mutable name locally without changing shared account fixtures."""
    import secrets
    from types import SimpleNamespace
    from tests.support.client import digest
    account = SimpleNamespace(username="contract_" + secrets.token_hex(8), password=secrets.token_urlsafe(24))
    response = admin.request("POST", "/admin/register-user", json={
        "username": account.username, "password": digest(account.password), "role": "USER"})
    assert response.status_code == 200
    with closing(HttpClient(base_url)) as client:
        account.client = client.login(account.username, account.password)
        try:
            yield account
        finally:
            response = admin.request("DELETE", "/admin/delete-user", json={"username": account.username})
            assert response.status_code == 200, response.text


@pytest.mark.http
@pytest.mark.parametrize("path", [STATUS, RENAME])
@pytest.mark.parametrize("actor_role", ["anonymous", "USER", "ADMIN-no-csrf", "ADMIN-wrong-csrf"])
def test_mutation_permissions_and_csrf(admin, accounts, base_url, path, actor_role):
    owner = accounts.create()
    body = {"username": owner.username, "enabled": False, "oldUsername": owner.username,
            "newUsername": owner.username + "_renamed"}
    with closing(HttpClient(base_url)) as anonymous:
        actor = anonymous if actor_role == "anonymous" else owner.client if actor_role == "USER" else admin
        response = actor.request("PUT", path, json=body, csrf=actor_role == "USER",
                                 headers={"X-CSRF-TOKEN": "wrong"} if actor_role == "ADMIN-wrong-csrf" else {})
        if actor_role == "anonymous":
            assert response.status_code == 302
            assert urlsplit(response.headers["Location"]).path.split(";", 1)[0] == "/login"
        elif actor_role == "USER":
            assert (response.status_code, response.text) == (400, "Forbidden")
        else:
            assert response.status_code == 403
    assert_active(owner.client)
    assert_active(admin)
    accounts.login(owner.username, owner.password)


@pytest.mark.http
@pytest.mark.parametrize("value, enabled", [(True, True), ("TrUe", True), (False, False),
    ("false", False), (" true ", False), (None, False), ("", False), ("garbage", False), (1, False)])
def test_status_scalar_conversion_and_repetition(admin, accounts, base_url, value, enabled):
    owner = accounts.create()
    for _ in range(2):
        response = admin.request("PUT", STATUS, json={"username": owner.username, "enabled": value})
        message = "User enabled successfully" if enabled else "User disabled successfully"
        assert (response.status_code, response.text) == (200, message)
        with closing(HttpClient(base_url)) as fresh:
            fresh.login(owner.username, owner.password, success=enabled)
    assert_revoked(owner.client)
    assert_active(admin)
    assert admin.request("PUT", STATUS, json={"username": owner.username, "enabled": True}).status_code == 200
    accounts.login(owner.username, owner.password)


@pytest.mark.http
def test_status_missing_enabled_means_false(admin, accounts, base_url):
    owner = accounts.create()
    response = admin.request("PUT", STATUS, json={"username": owner.username})
    assert (response.status_code, response.text) == (200, "User disabled successfully")
    assert_revoked(owner.client)
    with closing(HttpClient(base_url)) as fresh:
        fresh.login(owner.username, owner.password, success=False)


@pytest.mark.http
@pytest.mark.parametrize("username", [None, "", " ", "contract_missing", "CONTRACT_MISSING"])
def test_status_invalid_target(admin, username):
    response = admin.request("PUT", STATUS, json={"username": username, "enabled": False})
    assert (response.status_code, response.text) == (400, "Invalid user or operation failed")
    assert_active(admin)


@pytest.mark.http
@pytest.mark.parametrize("path", [STATUS, RENAME])
@pytest.mark.parametrize("body", [[], None, {"username": []}, {"username": {}}])
def test_mutation_malformed_body(admin, path, body):
    import json
    response = admin.request("PUT", path, data=json.dumps(body), headers={"Content-Type": "application/json"})
    assert response.status_code == 400
    assert_active(admin)


@pytest.mark.http
@pytest.mark.parametrize("new_name", [None, "", " ", " bad", "bad ", "same", "case", "duplicate", "duplicate-case"])
def test_rename_invalid_or_reserved_name(admin, accounts, new_name):
    owner, other = accounts.create(), accounts.create()
    name = {"same": owner.username, "case": owner.username.upper(), "duplicate": other.username,
            "duplicate-case": other.username.upper()}.get(new_name, new_name)
    response = admin.request("PUT", RENAME, json={"oldUsername": owner.username, "newUsername": name})
    assert (response.status_code, response.text) == (400, "Invalid user or username")
    assert_active(owner.client)
    assert_active(other.client)
    accounts.login(owner.username, owner.password)


@pytest.mark.http
@pytest.mark.parametrize("body", [{}, {"newUsername": "contract_fresh"},
    {"oldUsername": None, "newUsername": "contract_fresh"},
    {"oldUsername": "", "newUsername": "contract_fresh"}])
def test_rename_missing_fields(admin, body):
    response = admin.request("PUT", RENAME, json=body)
    assert (response.status_code, response.text) == (400, "Invalid user or username")
    assert_active(admin)


@pytest.mark.legacy
@pytest.mark.parametrize("operation", ["rename", "disable", "enable-again"])
def test_account_change_revokes_all_sockets(admin, accounts, rename_account, legacy_sockets, base_url, operation):
    owner, outsider = rename_account, accounts.create()
    sibling = accounts.login(owner.username, owner.password)
    current, second = legacy_sockets(owner.client), legacy_sockets(sibling)
    unrelated = legacy_sockets(outsider.client)
    old_name = owner.username
    if operation == "rename":
        new_name = old_name + "_new"
        response = admin.request("PUT", RENAME, json={"oldUsername": old_name, "newUsername": new_name})
        assert (response.status_code, response.text) == (200, "Username updated successfully")
        owner.username = new_name
    else:
        response = admin.request("PUT", STATUS, json={"username": old_name, "enabled": operation == "enable-again"})
        expected = "User enabled successfully" if operation == "enable-again" else "User disabled successfully"
        assert (response.status_code, response.text) == (200, expected)
    current.assert_closed()
    second.assert_closed()
    assert_revoked(owner.client)
    assert_revoked(sibling)
    assert_active(admin)
    assert_active(outsider.client)
    unrelated.send_json({"payload": "unaffected"})
    assert json_message(unrelated)["payload"] == "unaffected"
    if operation != "enable-again":
        with closing(HttpClient(base_url)) as rejected:
            rejected.login(old_name, owner.password, success=False)
    if operation == "disable":
        assert admin.request("PUT", STATUS, json={"username": old_name, "enabled": True}).status_code == 200
    fresh = legacy_sockets(accounts.login(owner.username, owner.password))
    fresh.send_json({"payload": "fresh after mutation"})
    assert json_message(fresh)["payload"] == "fresh after mutation"
    if operation == "rename":
        # Repeating the successful request collides with the now-reserved new name.
        response = admin.request("PUT", RENAME, json={"oldUsername": old_name, "newUsername": owner.username})
        assert (response.status_code, response.text) == (400, "Invalid user or username")


@pytest.mark.legacy
@pytest.mark.parametrize("operation", ["rename", "disable"])
def test_account_change_before_connect(admin, rename_account, operation):
    owner = rename_account
    parts = urlsplit(owner.client.base_url)
    ws = websocket.create_connection(urlunsplit(("ws", parts.netloc, "/clipsocket", "", "")),
        cookie=owner.client.websocket_cookie(), timeout=5, subprotocols=["v12.stomp"], http_no_proxy=[parts.hostname])
    try:
        if operation == "rename":
            new_name = owner.username + "_new"
            response = admin.request("PUT", RENAME, json={"oldUsername": owner.username, "newUsername": new_name})
            assert response.status_code == 200
            owner.username = new_name
        else:
            assert admin.request("PUT", STATUS, json={"username": owner.username, "enabled": False}).status_code == 200
        try:
            ws.send_binary(encode_frame("CONNECT", {"accept-version": "1.2", "host": parts.hostname}))
            opcode, _ = ws.recv_data()
            assert opcode == websocket.ABNF.OPCODE_CLOSE
        except websocket.WebSocketConnectionClosedException:
            pass
    finally:
        ws.close()


@pytest.mark.http
@pytest.mark.parametrize("username", [123456789, False])
def test_logout_scalar_username_conversion(admin, username):
    response = admin.request("DELETE", LOGOUTS[1], json={"username": username})
    assert (response.status_code, response.text) == (400, "User not found")


@pytest.mark.http
def test_status_target_case_is_significant(admin, accounts):
    owner = accounts.create()
    response = admin.request("PUT", STATUS, json={"username": owner.username.upper(), "enabled": False})
    assert (response.status_code, response.text) == (400, "Invalid user or operation failed")
    assert_active(owner.client)
    accounts.login(owner.username, owner.password)


@pytest.mark.http
@pytest.mark.parametrize("path", [STATUS, RENAME, LOGOUTS[1]])
def test_map_payload_rejects_container_even_in_unknown_field(admin, accounts, path):
    owner = accounts.create()
    response = admin.request("DELETE" if path == LOGOUTS[1] else "PUT", path, json={
        "username": owner.username, "oldUsername": owner.username,
        "newUsername": owner.username + "_renamed", "enabled": False, "extra": []})
    assert response.status_code == 400
    assert_active(owner.client)
