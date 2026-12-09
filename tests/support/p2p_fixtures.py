"""Standalone P2P plugin; no P2S profile fixture or implicit test selection."""
import os
from contextlib import ExitStack
from pathlib import Path
from urllib.parse import urlsplit

import pytest

from tests.support.client import HttpClient
from tests.support.fixtures import account_scope
from tests.support.p2p_client import Peer

PROFILE = "p2p-memory-sessions"
ORIGIN = "https://p2p.contract.invalid"
STUN = "stun:contract.invalid:3478"


def pytest_addoption(parser):
    parser.addoption("--p2p-url", required=False)
    parser.addoption("--p2p-profile", choices=[PROFILE], default=PROFILE)
    parser.addoption("--p2p-global-cap", type=int, default=-1)
    parser.addoption("--p2p-user-cap", type=int, default=-1)
    parser.addoption("--p2p-rate", type=int, default=-1)
    parser.addoption("--p2p-artifacts", default="reports/p2p-failures")
    parser.addoption("--p2p-replay")
    parser.addoption("--p2p-admin-user", default="admin")


def validate_profile(client):
    assert client.request("GET", "/server-mode").json() == {"mode": "P2P"}, "Endpoint is not P2P"
    assert client.request("GET", "/stun-url").json() == {"url": STUN}, "STUN profile did not apply"


@pytest.fixture(scope="session")
def base_url(request):
    value = request.config.getoption("--p2p-url") or ""
    parts = urlsplit(value)
    if parts.scheme not in ("http", "https") or not parts.netloc or parts.username or parts.query or parts.fragment:
        raise pytest.UsageError("--p2p-url must identify an explicit disposable HTTP(S) server without credentials")
    return value.rstrip("/")


@pytest.fixture(scope="session")
def admin(base_url, request):
    password = os.environ.get("CC_TEST_ADMIN_PASSWORD")
    if not password:
        raise pytest.UsageError("Set CC_TEST_ADMIN_PASSWORD for this disposable instance")
    client = HttpClient(base_url)
    try:
        client.login(request.config.getoption("--p2p-admin-user"), password)
        assert client.request("GET", "/whoami").json()["role"] == "ADMIN"
        validate_profile(client)
        yield client
    finally:
        client.close()


@pytest.fixture
def accounts(admin, base_url):
    with account_scope(admin, base_url) as resources:
        yield resources


@pytest.fixture
def connect(accounts):
    with ExitStack() as stack:
        def open_peer(http, **kwargs):
            peer = Peer(http, **kwargs)
            stack.callback(peer.close)
            return peer
        yield open_peer


@pytest.fixture
def restore_admin(admin, request):
    yield
    if admin.request("GET", "/whoami").status_code != 200:
        admin.login(request.config.getoption("--p2p-admin-user"), os.environ["CC_TEST_ADMIN_PASSWORD"])


@pytest.fixture
def artifact_dir(request):
    path = Path(request.config.getoption("--p2p-artifacts"))
    path.mkdir(parents=True, exist_ok=True)
    return path


@pytest.fixture
def renamable_account(admin, base_url):
    """A mutable-name resource, separate from shared immutable-name account_scope."""
    import secrets
    from types import SimpleNamespace
    from tests.support.client import digest
    account = SimpleNamespace(username="contract_" + secrets.token_hex(8), password=secrets.token_urlsafe(24))
    assert admin.request("POST", "/admin/register-user", json={"username": account.username,
        "password": digest(account.password), "role": "USER"}).status_code == 200
    account.client = HttpClient(base_url)
    try:
        account.client.login(account.username, account.password)
        yield account
    finally:
        account.client.close()
        assert admin.request("DELETE", "/admin/delete-user", json={"username": account.username}).status_code == 200
