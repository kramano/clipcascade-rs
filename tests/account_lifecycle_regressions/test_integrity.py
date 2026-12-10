"""Strict integrity requirements, also runnable against a defective reference."""
from concurrent.futures import ThreadPoolExecutor
from threading import Barrier

import pytest

from tests.account_lifecycle.test_policy import Clients
from tests.support.client import digest
from tests.sessions.test_restart import revoked


def test_concurrent_creation_cannot_overbook_last_quota(lifecycle_server):
    server = lifecycle_server(settings={"MAX_USER_ACCOUNTS": 1})
    with Clients(server) as c:
        clients = [c.copy(c.admin) for _ in range(8)]
        barrier = Barrier(len(clients))

        def register(pair):
            index, client = pair
            barrier.wait(timeout=10)
            result = client.request("POST", "/admin/register-user", json={
                "username": f"racer{index}", "password": digest("secret"), "role": "USER", "enabled": True})
            assert result.status_code in (200, 400), result.text
            return result.status_code

        with ThreadPoolExecutor(max_workers=len(clients)) as executor:
            results = list(executor.map(register, enumerate(clients)))
        assert results.count(200) == 1, f"Last quota must admit exactly one creation: {results}"
        server.restart()
        c.create("overflow-after-restart", expect=400)


@pytest.mark.parametrize("operation", ["delete", "rename"])
def test_freed_name_reuse_never_revives_old_cookie(lifecycle_server, operation):
    server = lifecycle_server()
    with Clients(server) as c:
        c.create("Straße")
        original = c.client().login("Straße", "secret")
        old = c.copy(original)
        if operation == "delete":
            result = c.admin.request("DELETE", "/admin/delete-user", json={"username": "Straße"})
        else:
            result = c.admin.request("PUT", "/admin/update-username", json={"oldUsername": "Straße", "newUsername": "renamed"})
        assert result.status_code == 200, result.text
        revoked(old)
        c.create("STRASSE")
        c.client().login("STRASSE", "secret")
        server.restart(crash=True)
        revoked(old)
        c.client().login("STRASSE", "secret")
