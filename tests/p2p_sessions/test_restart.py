"""Same independent P2P/cookie assertions after clean and abrupt restarts."""
from contextlib import ExitStack, closing
import pytest
import websocket
from tests.support.client import HttpClient, digest
from tests.support.p2p_client import Peer, joined, signal
from tests.support.p2p_fixtures import validate_profile
from tests.sessions.test_restart import active, revoked, replay_cookie, create


@pytest.mark.parametrize("crash", [False, True])
def test_durable_cookie_gets_fresh_peer_and_old_uuid_never_routes(session_server, crash):
    server = session_server()
    with ExitStack() as stack:
        client = stack.enter_context(closing(HttpClient(server.base_url)))
        client.login("admin", server.admin_password)
        validate_profile(client)
        def connect(http):
            return stack.enter_context(closing(Peer(http)))
        a = joined(connect, client)
        old_id, cookie = a.id, client.websocket_cookie()
        signal(a, a)
        server.restart(crash=crash)
        active(client, "admin")
        assert client.websocket_cookie() == cookie
        b = joined(connect, client)
        assert b.id != old_id
        b.send({"type": "OFFER", "toPeerId": old_id, "fromPeerId": b.id})
        signal(b, b, payload="fresh-binding")
        b.silent()
        old = stack.enter_context(closing(replay_cookie(client)))
        assert client.request("POST", "/logout").status_code == 302
        b.closed(1008)
        server.restart(crash=crash)
        revoked(old)
        with pytest.raises(websocket.WebSocketBadStatusException):
            connect(old)


@pytest.mark.parametrize("operation", ["self", "user", "global", "password", "admin_password", "rename", "disable", "delete"])
def test_recovered_binding_revokes_sockets_and_stays_revoked_after_crash(session_server, operation):
    server = session_server()
    with ExitStack() as stack:
        admin = stack.enter_context(closing(HttpClient(server.base_url)))
        admin.login("admin", server.admin_password)
        name, password = create(admin)
        client = stack.enter_context(closing(HttpClient(server.base_url)))
        client.login(name, password)
        old = stack.enter_context(closing(replay_cookie(client)))
        server.restart()
        active(admin, "admin")
        active(client, name)
        def connect(http):
            return stack.enter_context(closing(Peer(http)))
        a = joined(connect, client)
        b = joined(connect, client, [a])
        signal(a, b)
        if operation == "self":
            response = client.request("DELETE", "/logout-session")
        elif operation == "user":
            response = admin.request("DELETE", "/admin/logout-user-session", json={"username": name})
        elif operation == "global":
            response = admin.request("DELETE", "/admin/logout-all-sessions")
        elif operation == "password":
            response = client.request("PUT", "/update-password", json={"newPassword": digest("changed")})
        elif operation == "admin_password":
            response = admin.request("PUT", "/admin/update-user-password", json={"username": name, "newPassword": digest("changed")})
        elif operation == "rename":
            response = admin.request("PUT", "/admin/update-username", json={"oldUsername": name, "newUsername": name + "new"})
        elif operation == "disable":
            response = admin.request("PUT", "/admin/toggle-user-status", json={"username": name, "enabled": False})
        else:
            response = admin.request("DELETE", "/admin/delete-user", json={"username": name})
        assert response.status_code == 200
        a.closed(1008, members=[a, b])
        b.closed(1008, members=[a, b])
        server.restart(crash=True)
        revoked(old)
        with pytest.raises(websocket.WebSocketBadStatusException):
            connect(old)
