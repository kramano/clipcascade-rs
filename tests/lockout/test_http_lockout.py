"""Same HTTP-only assertions for either server in the configured lockout profile."""
from contextlib import ExitStack
import time
from urllib.parse import urlsplit

import pytest

from tests.support.client import HttpClient, digest


class Clients:
    def __init__(self, server):
        self.server = server
        self.stack = ExitStack()
        self.admin = self.client().login("admin", server.admin_password)

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.stack.close()

    def client(self, ip=None):
        client = HttpClient(self.server.base_url)
        self.stack.callback(client.close)
        if ip:
            client.session.headers["X-Forwarded-For"] = ip
        return client

    def create(self, name):
        result = self.admin.request("POST", "/admin/register-user", json={
            "username": name, "password": digest("secret"), "role": "USER", "enabled": True})
        assert (result.status_code, result.text) == (200, "User registered successfully")

    def unlock(self, name):
        result = self.admin.request("PUT", "/admin/unlock-user", json={"username": name})
        assert (result.status_code, result.text) == (200, "User unlocked successfully")


def denied(client):
    response = client.request("GET", "/whoami")
    assert response.status_code == 302
    assert urlsplit(response.headers["Location"]).path == "/login"


def test_threshold_success_reset_unlock_and_expiry(lockout_server):
    server = lockout_server()
    with Clients(server) as c:
        c.create("alice")
        client = c.client()
        client.login("alice", "wrong", success=False)
        client.login("alice", "secret")  # triggering attempt can succeed
        client = c.client()
        client.login("alice", "wrong", success=False)
        client.login("alice", "wrong", success=False)
        client.login("alice", "secret", success=False)
        denied(client)
        c.unlock("alice")
        client.login("alice", "secret")
        # Success reset: neither of the preceding locks accelerates this counter.
        client = c.client()
        client.login("alice", "wrong", success=False)
        client.login("alice", "wrong", success=False)
        client.login("alice", "secret", success=False)
        # Poll the externally observed boundary; no guessed delay establishes expiry.
        deadline = time.monotonic() + 8
        while True:
            response = client.request("POST", "/login", csrf=False, data={
                "username": "alice", "password": digest("secret"),
                "_csrf": login_token(client),
            })
            assert response.status_code == 302
            target = urlsplit(response.headers["Location"])
            if target.path == "/" and not target.query:
                break
            assert (target.path, target.query) == ("/login", "error")
            assert time.monotonic() < deadline, "Lock never expired"
            time.sleep(0.1)
        assert client.request("GET", "/whoami").json()["username"] == "alice"


def login_token(client):
    from tests.support.client import CsrfParser
    page = client.request("GET", "/login")
    assert page.status_code == 200
    parser = CsrfParser()
    parser.feed(page.text)
    assert parser.token
    return parser.token


def test_unlock_permissions_csrf_payload_and_tracker_presence(lockout_server):
    server = lockout_server(limits={"LOCK_TIMEOUT_SECONDS": 60})
    with Clients(server) as c:
        c.create("alice")
        result = c.admin.request("PUT", "/admin/unlock-user", json={"username": "alice"})
        assert (result.status_code, result.text) == (400, "Invalid user or operation failed")
        anon = c.client()
        result = anon.request("PUT", "/admin/unlock-user", json={"username": "admin"})
        assert result.status_code == 302
        assert urlsplit(result.headers["Location"]).path.split(";", 1)[0] == "/login"
        user = c.client().login("alice", "secret")
        blocked = c.client()
        blocked.login("alice", "wrong", success=False)
        blocked.login("alice", "wrong", success=False)
        result = user.request("PUT", "/admin/unlock-user", json={"username": "alice"})
        assert (result.status_code, result.text) == (400, "Forbidden")
        blocked.login("alice", "secret", success=False)
        for headers in [{}, {"X-CSRF-TOKEN": "invalid"}]:
            result = c.admin.request("PUT", "/admin/unlock-user", csrf=False, headers=headers,
                                     json={"username": "alice"})
            assert result.status_code == 403
            blocked.login("alice", "secret", success=False)
        for payload in [{}, {"username": None}, {"username": ""}, {"username": " "},
                        {"username": "missing"}, {"username": 123}, {"username": True}]:
            result = c.admin.request("PUT", "/admin/unlock-user", json=payload)
            assert (result.status_code, result.text) == (400, "Invalid user or operation failed")
        for payload in [{"username": []}, {"username": {}}]:
            assert c.admin.request("PUT", "/admin/unlock-user", json=payload).status_code == 400
        blocked.login("alice", "secret", success=False)
        c.unlock("alice")
        blocked.login("alice", "secret")
        c.unlock("alice")
        c.unlock("admin")
        assert user.request("GET", "/whoami").json()["username"] == "alice"


def test_multiple_ips_and_unrelated_users(lockout_server):
    server = lockout_server(limits={"LOCK_TIMEOUT_SECONDS": 60})
    with Clients(server) as c:
        c.create("alice")
        c.create("bob")
        first = c.client("192.0.2.1")
        first.login("alice", "wrong", success=False)
        first.login("alice", "wrong", success=False)
        c.client("192.0.2.2").login("alice", "secret")
        first.login("alice", "secret", success=False)  # other-IP success preserves first lock
        c.client("192.0.2.2").login("alice", "wrong", success=False)
        c.client("192.0.2.3").login("alice", "secret", success=False)  # unique-IP trigger denies
        c.client("192.0.2.4").login("alice", "secret", success=False)
        c.client("192.0.2.1").login("bob", "secret")
        c.unlock("alice")
        c.client("192.0.2.1").login("alice", "secret")


@pytest.mark.parametrize("persistent", [False, True])
def test_tracker_is_process_local_while_sessions_keep_their_profile(lockout_server, persistent):
    server = lockout_server(persistent=persistent)
    with Clients(server) as c:
        c.create("alice")
        previous = c.client().login("alice", "secret")
        attacker = c.client()
        attacker.login("alice", "wrong", success=False)
        attacker.login("alice", "wrong", success=False)
        attacker.login("alice", "secret", success=False)
        assert previous.request("GET", "/whoami").json()["username"] == "alice"
        server.restart()
        if persistent:
            assert previous.request("GET", "/whoami").json()["username"] == "alice"
        else:
            denied(previous)
        c.client().login("alice", "secret")
