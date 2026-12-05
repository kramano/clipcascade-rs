"""HTTP session lifecycle, CSRF and account operations shared by both servers."""
import secrets
from contextlib import closing
from urllib.parse import urlsplit

import pytest

from tests.support.client import CsrfParser, HttpClient, digest
from .test_contract import assert_unauthenticated

pytestmark = [pytest.mark.contract, pytest.mark.http]


def login_token(client):
    page = client.request("GET", "/login")
    assert page.status_code == 200
    assert page.headers["Content-Type"].startswith("text/html")
    parser = CsrfParser()
    parser.feed(page.text)
    assert parser.token
    return parser.token


def assert_active(client):
    response = client.request("GET", "/validate-session")
    assert response.status_code == 200
    assert response.text == "OK"


def assert_revoked(client):
    response = client.request("GET", "/whoami")
    assert_unauthenticated(response)
    assert urlsplit(response.headers["Location"]).query == "expired"
    assert response.text == ""
    response = client.request("GET", "/whoami")
    assert_unauthenticated(response)
    assert not urlsplit(response.headers["Location"]).query


@pytest.mark.parametrize("authenticated", [False, True])
def test_login_and_logout_pages_contain_csrf(accounts, base_url, authenticated):
    account = accounts.create() if authenticated else None
    with closing(HttpClient(base_url)) as anonymous:
        client = account.client if account else anonymous
        login_token(client)
        page = client.request("GET", "/logout")
        assert page.status_code == 200
        assert page.headers["Content-Type"].startswith("text/html")
        parser = CsrfParser()
        parser.feed(page.text)
        assert parser.token
        if account:
            assert_active(client)


def test_login_rotates_anonymous_session_and_csrf(accounts, base_url):
    account = accounts.create()
    with closing(HttpClient(base_url)) as client, closing(HttpClient(base_url)) as replay:
        anonymous_token = login_token(client)
        anonymous_cookie = client.session.cookies.get("JSESSIONID")
        assert anonymous_cookie
        cookie = next(c for c in client.session.cookies if c.name == "JSESSIONID")
        assert cookie.path == "/" and cookie.has_nonstandard_attr("HttpOnly")
        assert cookie.discard and cookie.expires is None
        replay.session.cookies = client.session.cookies.copy()
        client.login(account.username, account.password)
        assert client.session.cookies.get("JSESSIONID") != anonymous_cookie
        cookie = next(c for c in client.session.cookies if c.name == "JSESSIONID")
        assert cookie.discard and cookie.expires is None
        assert set(client.csrf) == {"token", "headerName", "parameterName"}
        assert client.csrf["headerName"] == "X-CSRF-TOKEN"
        assert client.csrf["parameterName"] == "_csrf"
        assert_unauthenticated(replay.request("GET", "/whoami"))
        response = client.request("PUT", "/update-password", csrf=False,
                                  headers={"X-CSRF-TOKEN": anonymous_token},
                                  json={"newPassword": digest("not-installed")})
        assert response.status_code == 403
        assert_active(client)
        accounts.login(account.username, account.password)


@pytest.mark.parametrize("invalid_token", [None, "invalid"])
def test_login_requires_csrf(accounts, base_url, invalid_token):
    account = accounts.create()
    with closing(HttpClient(base_url)) as client:
        login_token(client)
        fields = {"username": account.username, "password": digest(account.password)}
        if invalid_token is not None:
            fields["_csrf"] = invalid_token
        response = client.request("POST", "/login", csrf=False, data=fields)
        assert_unauthenticated(response)
        assert not urlsplit(response.headers["Location"]).query
        assert_unauthenticated(client.request("GET", "/whoami"))


def test_csrf_is_bound_to_anonymous_session(accounts, base_url):
    account = accounts.create()
    with closing(HttpClient(base_url)) as client, closing(HttpClient(base_url)) as other:
        login_token(client)
        other_token = login_token(other)
        response = client.request("POST", "/login", csrf=False, data={
            "username": account.username, "password": digest(account.password), "_csrf": other_token,
        })
        assert_unauthenticated(response)
        assert not urlsplit(response.headers["Location"]).query
        assert_unauthenticated(client.request("GET", "/whoami"))


def test_login_accepts_csrf_header(accounts, base_url):
    account = accounts.create()
    with closing(HttpClient(base_url)) as client:
        token = login_token(client)
        response = client.request("POST", "/login", csrf=False,
                                  headers={"X-CSRF-TOKEN": token}, data={
                                      "username": account.username, "password": digest(account.password),
                                  })
        assert response.status_code == 302
        destination = urlsplit(response.headers["Location"])
        assert destination.path == "/" and not destination.query
        assert client.request("GET", "/whoami").json() == {
            "username": account.username, "role": "USER",
        }


@pytest.mark.parametrize("transport", ["header", "form"])
def test_http_logout_revokes_only_current_login(accounts, base_url, transport):
    owner, outsider = accounts.create(), accounts.create()
    sibling = accounts.login(owner.username, owner.password)
    with closing(HttpClient(base_url)) as replay:
        replay.session.cookies = owner.client.session.cookies.copy()
        arguments = {} if transport == "header" else {
            "csrf": False, "data": {"_csrf": owner.client.csrf["token"]},
        }
        response = owner.client.request("POST", "/logout", **arguments)
        assert response.status_code == 302
        destination = urlsplit(response.headers["Location"])
        assert destination.path == "/login" and destination.query == "logout"
        assert_unauthenticated(owner.client.request("GET", "/whoami"))
        assert_unauthenticated(replay.request("GET", "/whoami"))
        assert_active(sibling)
        assert_active(outsider.client)


@pytest.mark.parametrize("invalid_token", [None, "invalid"])
def test_denied_logout_keeps_login_active(accounts, invalid_token):
    owner = accounts.create()
    headers = {} if invalid_token is None else {"X-CSRF-TOKEN": invalid_token}
    response = owner.client.request("POST", "/logout", csrf=False, headers=headers)
    assert response.status_code == 403
    assert_active(owner.client)


def test_http_password_change_revokes_all_user_logins(accounts, base_url):
    owner, outsider = accounts.create(), accounts.create()
    sibling = accounts.login(owner.username, owner.password)
    replacement = secrets.token_urlsafe(24)
    response = owner.client.request("PUT", "/update-password", json={"newPassword": digest(replacement)})
    assert response.status_code == 200
    assert response.text == "Password updated successfully"
    assert_revoked(owner.client)
    assert_revoked(sibling)
    assert_active(outsider.client)
    with closing(HttpClient(base_url)) as old:
        old.login(owner.username, owner.password, success=False)
    accounts.login(owner.username, replacement)


def test_csrf_from_other_login_cannot_change_password(accounts):
    owner = accounts.create()
    sibling = accounts.login(owner.username, owner.password)
    response = owner.client.request("PUT", "/update-password", csrf=False,
                                    headers={"X-CSRF-TOKEN": sibling.csrf["token"]},
                                    json={"newPassword": digest("not-installed")})
    assert response.status_code == 403
    assert_active(owner.client)
    assert_active(sibling)
    accounts.login(owner.username, owner.password)


@pytest.mark.parametrize("body", [{}, {"newPassword": ""}])
def test_invalid_password_update_has_no_effect(accounts, body):
    owner = accounts.create()
    response = owner.client.request("PUT", "/update-password", json=body)
    assert response.status_code == 400
    assert response.text == "Invalid user or password"
    assert_active(owner.client)
    accounts.login(owner.username, owner.password)


def test_admin_password_update_revokes_target_logins(admin, accounts, base_url):
    target, outsider = accounts.create(), accounts.create()
    sibling = accounts.login(target.username, target.password)
    replacement = secrets.token_urlsafe(24)
    response = admin.request("PUT", "/admin/update-user-password", json={
        "username": target.username, "newPassword": digest(replacement),
    })
    assert response.status_code == 200
    assert response.text == "Password updated successfully"
    assert_revoked(target.client)
    assert_revoked(sibling)
    assert_active(outsider.client)
    assert_active(admin)
    with closing(HttpClient(base_url)) as old:
        old.login(target.username, target.password, success=False)
    accounts.login(target.username, replacement)


def test_admin_delete_revokes_target_logins(admin, accounts, base_url):
    target, outsider = accounts.create(), accounts.create()
    sibling = accounts.login(target.username, target.password)
    accounts.delete(target)
    assert_revoked(target.client)
    assert_revoked(sibling)
    assert_active(outsider.client)
    assert_active(admin)
    with closing(HttpClient(base_url)) as deleted:
        deleted.login(target.username, target.password, success=False)
    response = admin.request("POST", "/admin/register-user", json={
        "username": target.username, "password": digest(target.password), "role": "USER",
    })
    assert response.status_code == 400
    assert response.text == "User already exists or invalid user"


def test_user_cannot_delete_another_account(accounts):
    actor, victim = accounts.create(), accounts.create()
    response = actor.client.request("DELETE", "/admin/delete-user", json={"username": victim.username})
    assert response.status_code == 400
    assert response.text == "Forbidden"
    assert_active(actor.client)
    assert_active(victim.client)
    accounts.login(victim.username, victim.password)


@pytest.mark.parametrize("actor_role", ["USER", "ADMIN"])
def test_register_authorization_has_no_effect(admin, accounts, base_url, actor_role):
    actor = accounts.create().client if actor_role == "USER" else admin
    username, password = "contract_" + secrets.token_hex(8), secrets.token_urlsafe(24)
    response = actor.request("POST", "/admin/register-user", json={
        "username": username, "password": digest(password),
        "role": "USER" if actor_role == "USER" else "ADMIN", "enabled": True,
    })
    assert response.status_code == 400
    assert response.text == ("Forbidden" if actor_role == "USER" else "Role must be user")
    assert_active(actor)
    with closing(HttpClient(base_url)) as uncreated:
        uncreated.login(username, password, success=False)


@pytest.mark.parametrize("case_variant", [False, True])
def test_duplicate_registration_has_no_effect(admin, accounts, case_variant):
    owner = accounts.create()
    response = admin.request("POST", "/admin/register-user", json={
        "username": owner.username.upper() if case_variant else owner.username,
        "password": digest("not-installed"), "role": "USER",
    })
    assert response.status_code == 400
    assert response.text == "User already exists or invalid user"
    assert_active(owner.client)
    accounts.login(owner.username, owner.password)


def test_login_username_is_case_sensitive(accounts, base_url):
    owner = accounts.create()
    with closing(HttpClient(base_url)) as client:
        client.login(owner.username.upper(), owner.password, success=False)
        assert_unauthenticated(client.request("GET", "/whoami"))


def test_disabled_account_cannot_login(accounts, base_url):
    owner = accounts.create(enabled=False)
    with closing(HttpClient(base_url)) as client:
        client.login(owner.username, owner.password, success=False)
        assert_unauthenticated(client.request("GET", "/whoami"))


def test_admin_account_cannot_be_deleted(admin):
    username = admin.request("GET", "/whoami").json()["username"]
    response = admin.request("DELETE", "/admin/delete-user", json={"username": username})
    assert response.status_code == 400
    assert response.text == "admin user cannot be deleted"
    assert_active(admin)
