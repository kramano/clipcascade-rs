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
def test_admin_can_logout_self_and_repeat_target_logout(admin, accounts, restore_admin):
    owner = accounts.create()
    for _ in range(2):
        response = admin.request("DELETE", LOGOUTS[1], json={"username": owner.username})
        assert (response.status_code, response.text) == (200, f"User '{owner.username}' has been logged out of all active sessions.")
    name = admin.request("GET", "/whoami").json()["username"]
    response = admin.request("DELETE", LOGOUTS[1], json={"username": name})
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
