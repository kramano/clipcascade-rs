import os
import secrets
from pathlib import Path
from contextlib import ExitStack, contextmanager
from types import SimpleNamespace
from urllib.parse import urlsplit

import pytest

from .client import HttpClient, StompClient, digest


def pytest_addoption(parser):
    parser.addoption("--base-url", help="Disposable P2S server, Java or Rust")
    parser.addoption("--admin-user", default="admin")
    parser.addoption("--property-budget", choices=["local", "ci"], default="local")
    parser.addoption("--protocol-corpus", action="append", default=[],
                     help="Replay a v1 corpus file; repeat for several files")
    parser.addoption("--protocol-failures", default="reports/protocol-failures",
                     help="Sanitized last failing/shrinking scenarios")
    parser.addoption("--profile", choices=["p2s-memory-sessions", "p2s-durable-sessions"],
                     default="p2s-memory-sessions",
                     help="Agreed server configuration; does not configure an external server")


@pytest.fixture(scope="session")
def base_url(request):
    value = request.config.getoption("--base-url")
    if not value:
        raise pytest.UsageError("Contract tests require --base-url pointing to a disposable P2S server")
    parsed = urlsplit(value)
    if parsed.scheme not in ("http", "https") or not parsed.netloc or parsed.username:
        raise pytest.UsageError("--base-url must be an HTTP(S) URL without embedded credentials")
    return value.rstrip("/")


def admin_password():
    password_file = os.environ.get("CC_TEST_ADMIN_PASSWORD_FILE")
    password = Path(password_file).read_text() if password_file else os.environ.get("CC_TEST_ADMIN_PASSWORD")
    if not password:
        raise pytest.UsageError("Set CC_TEST_ADMIN_PASSWORD_FILE or CC_TEST_ADMIN_PASSWORD for the disposable server")
    return password


@pytest.fixture(scope="session")
def admin(base_url, request):
    password = admin_password()
    client = HttpClient(base_url)
    try:
        client.login(request.config.getoption("--admin-user"), password)
        assert client.request("GET", "/whoami").json()["role"] == "ADMIN"
        assert client.request("GET", "/server-mode").json() == {"mode": "P2S"}
        yield client
    finally:
        client.close()


@contextmanager
def account_scope(admin, base_url):
    """Fresh disposable resources for one attempt, including Hypothesis shrinking."""
    names = []
    clients = []

    def login(username, password):
        client = HttpClient(base_url)
        clients.append(client)
        return client.login(username, password)

    def create(*, enabled=True):
        name = "contract_" + secrets.token_hex(8)
        password = secrets.token_urlsafe(24)
        response = admin.request("POST", "/admin/register-user", json={
            "username": name, "password": digest(password), "role": "USER", "enabled": enabled,
        })
        assert response.status_code == 200, response.text
        names.append(name)
        return SimpleNamespace(username=name, password=password,
                               client=login(name, password) if enabled else None)

    def delete(account):
        response = admin.request("DELETE", "/admin/delete-user", json={"username": account.username})
        assert response.status_code == 200, response.text
        assert response.text == "User deleted successfully"
        names.remove(account.username)
        return response

    try:
        yield SimpleNamespace(create=create, login=login, delete=delete)
    finally:
        errors = []
        for name in reversed(names):
            try:
                response = admin.request("DELETE", "/admin/delete-user", json={"username": name})
                if response.status_code != 200:
                    errors.append(f"{name}: HTTP {response.status_code}")
            except Exception as error:
                errors.append(f"{name}: {type(error).__name__}")
        for client in clients:
            client.close()
        assert not errors, "Test-account cleanup failed: " + ", ".join(errors)


@pytest.fixture
def accounts(admin, base_url):
    with account_scope(admin, base_url) as resources:
        yield resources


@pytest.fixture
def sockets(accounts):
    # Depending on accounts guarantees sockets close before account cleanup.
    with ExitStack() as stack:
        def connect(http, capabilities=None, *, legacy=False):
            headers = {} if legacy else {"x-clipcascade-recipient-updates": "1"}
            headers.update(capabilities or {})
            client = StompClient(http, headers)
            stack.callback(client.close)
            client.subscribe(updates=not legacy)
            return client
        yield connect


@pytest.fixture
def legacy_sockets(accounts):
    """Legacy readiness is observed traffic, without capability/update support.

    The ordinary echo confirms SUBSCRIBE processing. An opt-out connection uses
    a witness: its subsequent SEND is observed there, then the witness replies.
    Exact random probe tokens are shared so setup traffic cannot pollute tests.
    No elapsed sleep is treated as evidence of subscription readiness.
    """
    probes = set()
    with ExitStack() as stack:
        def new(http, headers=None, **kwargs):
            client = StompClient(http, headers, probe_tokens=probes, **kwargs)
            stack.callback(client.close)
            return client

        def token():
            value = "contract-ready-" + secrets.token_hex(20)
            probes.add(value)
            return value

        def connect(http, headers=None, **kwargs):
            client = new(http, headers, **kwargs)
            client.subscribe(updates=False)
            probe = token()
            if (headers or {}).get("x-clipcascade-no-self-echo") != "true":
                client.send_probe(probe)
                client.await_probe(probe)
            else:
                witness = new(http)
                witness.subscribe(updates=False)
                witness.send_probe(probe)
                witness.await_probe(probe)
                forward = token()
                client.send_probe(forward)
                witness.await_probe(forward)
                reply = token()
                witness.send_probe(reply)
                client.await_probe(reply)
                witness.close()
            return client
        yield connect


def pytest_configure(config):
    from hypothesis import settings
    # Deterministic generation makes independent Java/Rust runs use the same draws.
    # Network deadlines live in the driver; Hypothesis CPU deadlines are unsuitable.
    for name, count in (("local", 4), ("ci", 12)):
        settings.register_profile("protocol-" + name, max_examples=count, deadline=None,
                                  derandomize=True, database=None, report_multiple_bugs=False)
    settings.load_profile("protocol-" + config.getoption("--property-budget"))


def pytest_generate_tests(metafunc):
    if "protocol_scenario_path" in metafunc.fixturenames:
        from pathlib import Path
        from .protocol_scenarios import load
        paths = metafunc.config.getoption("--protocol-corpus") or sorted(
            (Path(__file__).resolve().parents[1] / "corpus").glob("*.json"))
        if not paths:
            raise pytest.UsageError("Replay requires at least one corpus scenario")
        for path in paths:
            load(path)  # Fail collection for missing/malformed files; never skip.
        metafunc.parametrize("protocol_scenario_path", paths, ids=[Path(p).stem for p in paths])
