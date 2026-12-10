"""HTTP-only lifecycle contract; profiles/process differences belong to the runner."""
from contextlib import ExitStack
import time

import pytest

from tests.support.client import HttpClient, digest
from tests.sessions.test_restart import active, revoked, replay_cookie


class Clients:
    def __init__(self, server):
        self.server = server
        self.stack = ExitStack()
        self.admin = self.client().login("admin", server.admin_password)

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.stack.close()

    def client(self):
        client = HttpClient(self.server.base_url)
        self.stack.callback(client.close)
        return client

    def create(self, name, *, enabled=True, expect=200):
        result = self.admin.request("POST", "/admin/register-user", json={
            "username": name, "password": digest("secret"), "role": "USER", "enabled": enabled})
        assert result.status_code == expect, result.text
        assert result.text == ("User registered successfully" if expect == 200 else "User already exists or invalid user")

    def copy(self, client):
        copied = replay_cookie(client)
        self.stack.callback(copied.close)
        return copied


@pytest.mark.parametrize("cap", [-1, 0, 1, 2])
def test_regular_account_cap_admin_exemption_disabled_and_freed_quota(lifecycle_server, cap):
    server = lifecycle_server(settings={"MAX_USER_ACCOUNTS": cap})
    with Clients(server) as c:
        active(c.admin, "admin")
        admitted = 3 if cap == -1 else cap
        for i in range(admitted):
            c.create(f"user{i}", enabled=i != 0)
        if cap >= 0:
            c.create("overflow", expect=400)
        if admitted:
            c.client().login("user0", "secret", success=False)
            assert c.admin.request("DELETE", "/admin/delete-user", json={"username": "user0"}).status_code == 200
            c.create("replacement")
            c.client().login("replacement", "secret")
        server.restart()
        active(c.admin, "admin")
        if cap >= 0:
            c.create("after-restart-overflow", expect=400)


@pytest.mark.parametrize("persistent", [False, True])
def test_purge_disabled_by_default_and_negative_timeout(lifecycle_server, persistent):
    server = lifecycle_server(persistent=persistent)
    with Clients(server) as c:
        c.create("never-logged")
        c.create("logged")
        logged = c.client().login("logged", "secret")
        old = c.copy(logged)
        server.restart()
        c.client().login("never-logged", "secret")
        c.client().login("logged", "secret")
        if persistent:
            active(old, "logged")
        else:
            revoked(old)
        server.lifecycle = {"ACCOUNT_PURGE_TIMEOUT_SECONDS": -2}
        server.restart()
        c.client().login("logged", "secret")


@pytest.mark.parametrize("persistent", [False, True])
def test_opt_in_startup_purge_and_old_cookie_after_name_recreation(lifecycle_server, persistent):
    server = lifecycle_server(persistent=persistent)
    with Clients(server) as c:
        c.create("never-logged")
        c.create("disabled", enabled=False)
        c.create("logged")
        logged = c.client().login("logged", "secret")
        old = c.copy(logged)
        # Cross a known epoch-second boundary, not a guessed race delay. The
        # server and runner are disposable processes on the same local host.
        completed_second = int(time.time())
        deadline = time.monotonic() + 3
        while int(time.time()) <= completed_second:
            assert time.monotonic() < deadline
            time.sleep(0.02)
        server.lifecycle = {"ACCOUNT_PURGE_TIMEOUT_SECONDS": 0}
        server.restart()
        c.admin.login("admin", server.admin_password)
        active(c.admin, "admin")
        revoked(old)
        for name in ["never-logged", "logged"]:
            c.client().login(name, "secret", success=False)
        for name in ["never-logged", "disabled", "logged"]:
            # Also proves disabled/never-login accounts were really removed.
            c.create(name)
            c.client().login(name, "secret")
        server.lifecycle = None
        server.restart()
        revoked(old)
        c.client().login("logged", "secret")
