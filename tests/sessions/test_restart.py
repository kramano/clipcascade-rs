"""HTTP/WebSocket-only restart contract; process setup is supplied by the runner."""
from contextlib import closing
import json
import secrets
import time
from urllib.parse import urlsplit

import pytest

from tests.support.client import HttpClient, StompClient, digest


def active(client, username):
    response = client.request("GET", "/whoami")
    assert response.status_code == 200, response.text
    assert response.json()["username"] == username


def revoked(client):
    response = client.request("GET", "/whoami")
    assert response.status_code == 302, response.text
    assert urlsplit(response.headers["Location"]).path.split(";", 1)[0] == "/login"


def replay_cookie(client):
    replay = HttpClient(client.base_url)
    replay.session.cookies.update(client.session.cookies)
    replay.csrf = client.csrf
    return replay


def create(admin):
    name, password = "contract_" + secrets.token_hex(8), secrets.token_urlsafe(24)
    response = admin.request("POST", "/admin/register-user", json={
        "username": name, "password": digest(password), "role": "USER", "enabled": True,
    })
    assert response.status_code == 200, response.text
    return name, password


def echo(client):
    with closing(StompClient(client, {"x-clipcascade-recipient-updates": "1"})) as socket:
        socket.subscribe()
        payload = "restart-" + secrets.token_hex(8)
        socket.send_json({"payload": payload})
        assert json.loads(socket.message().body)["payload"] == payload


@pytest.mark.parametrize("crash", [False, True])
def test_same_cookie_restart_reconnect_and_csrf(session_server, crash):
    server = session_server()
    with closing(HttpClient(server.base_url)) as admin:
        admin.login("admin", server.admin_password)
        name, password = create(admin)
        with closing(HttpClient(server.base_url)) as client:
            client.login(name, password)
            cookie = client.websocket_cookie()
            echo(client)
            server.restart(crash=crash)
            active(client, name)
            assert client.websocket_cookie() == cookie
            echo(client)
            # CSRF survives, while an incorrect token remains forbidden.
            assert client.request("PUT", "/update-password", csrf=False,
                                  headers={"X-CSRF-TOKEN": "incorrect"},
                                  json={"newPassword": digest("changed")}).status_code == 403
            active(client, name)
            with closing(replay_cookie(client)) as old:
                assert old.websocket_cookie() == cookie
                assert client.request("POST", "/logout").status_code == 302
                server.restart()
                revoked(old)


@pytest.mark.parametrize("operation", ["current", "self", "user", "global", "password", "admin_password", "rename", "disable", "delete"])
@pytest.mark.parametrize("crash", [False, True])
def test_revocation_survives_restart(session_server, operation, crash):
    server = session_server()
    with closing(HttpClient(server.base_url)) as admin:
        admin.login("admin", server.admin_password)
        name, password = create(admin)
        with closing(HttpClient(server.base_url)) as client, closing(HttpClient(server.base_url)) as sibling:
            client.login(name, password)
            sibling.login(name, password)
            # Freeze the credential before logout can remove its browser cookie.
            with closing(replay_cookie(client)) as old:
                # Also exercise recovery followed by mutation: no original
                # process-local registry entries remain at mutation time.
                server.restart()
                active(admin, "admin")
                active(client, name)
                if operation == "current":
                    response = client.request("POST", "/logout")
                    assert response.status_code == 302
                elif operation == "self":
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
                assert response.status_code == (302 if operation == "current" else 200), response.text
                server.restart(crash=crash)
                revoked(old)
                if operation == "current":
                    active(sibling, name)
                    echo(sibling)
                else:
                    revoked(sibling)
                if operation == "global":
                    revoked(admin)
                else:
                    active(admin, "admin")


def test_memory_restart_and_disable_enable_never_restore_old_cookie(session_server):
    server = session_server()
    with closing(HttpClient(server.base_url)) as client:
        client.login("admin", server.admin_password)
        with closing(replay_cookie(client)) as durable:
            server.restart(persistent=False)
            revoked(durable)
            client.login("admin", server.admin_password)
            with closing(replay_cookie(client)) as memory:
                server.restart(persistent=False)
                revoked(memory)
                server.restart(persistent=True)
                revoked(durable)
                revoked(memory)
                client.login("admin", server.admin_password)
                echo(client)


def test_inactivity_expiry_survives_restart(session_server):
    # Spring's servlet TTL rounds to whole minutes; choose an explicit 60s
    # boundary shared by both servers. No requests touch the frozen cookie.
    server = session_server(ttl=60)
    with closing(HttpClient(server.base_url)) as client:
        client.login("admin", server.admin_password)
        with closing(replay_cookie(client)) as old:
            deadline = time.monotonic() + 62
            server.restart()
            while time.monotonic() < deadline:
                time.sleep(max(0, min(0.2, deadline - time.monotonic())))
            revoked(old)
            server.restart()
            revoked(old)


@pytest.mark.parametrize("cookie", ["not-a-session", "0", "x" * 128])
def test_invalid_cookie_is_unauthenticated(session_server, cookie):
    server = session_server()
    with closing(HttpClient(server.base_url)) as client:
        client.session.cookies.set("JSESSIONID", cookie)
        revoked(client)
