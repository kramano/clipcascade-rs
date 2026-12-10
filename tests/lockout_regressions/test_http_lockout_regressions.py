"""Strict security extensions/corrections; pinned Java is not expected to pass."""
from tests.lockout.test_http_lockout import Clients, denied


def test_untrusted_forwarding_cannot_bypass_lockout(lockout_server):
    server = lockout_server(trusted_proxy=False, limits={"MAX_UNIQUE_IP_ATTEMPTS": 15, "LOCK_TIMEOUT_SECONDS": 60})
    with Clients(server) as c:
        c.create("alice")
        for ip in ["192.0.2.1", "192.0.2.2"]:
            client = c.client(ip)
            client.session.headers["Forwarded"] = "for=" + ip
            client.login("alice", "wrong", success=False)
        client = c.client("192.0.2.3")
        client.login("alice", "secret", success=False)
        denied(client)


def test_unknown_name_history_survives_account_creation(lockout_server):
    server = lockout_server(limits={"LOCK_TIMEOUT_SECONDS": 60})
    with Clients(server) as c:
        client = c.client()
        client.login("future", "wrong", success=False)
        client.login("future", "wrong", success=False)
        c.create("future")
        client.login("future", "secret", success=False)
        denied(client)
        c.unlock("future")
        client.login("future", "secret")


def test_full_name_table_denies_new_account_login_without_eviction(lockout_server):
    server = lockout_server(limits={"LOCKOUT_MAX_USERS": 2, "LOCK_TIMEOUT_SECONDS": 60})
    with Clients(server) as c:
        c.client().login("unknown", "wrong", success=False)
        c.create("alice")
        client = c.client()
        client.login("alice", "secret", success=False)
        denied(client)
        assert c.admin.request("GET", "/whoami").json()["username"] == "admin"
