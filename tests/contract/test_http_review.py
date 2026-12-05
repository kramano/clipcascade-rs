"""Review regressions, with identical expectations on the pinned Java and Rust."""
from contextlib import closing
from urllib.parse import urlsplit

import pytest

from tests.support.client import HttpClient, digest
from .test_contract import assert_unauthenticated
from .test_http_sessions import assert_active, login_token

pytestmark = [pytest.mark.contract, pytest.mark.http]


@pytest.mark.parametrize("case", ["trim", "first_username", "missing_username", "missing_password", "missing_both"])
def test_login_servlet_form_semantics(accounts, base_url, case):
    owner = accounts.create()
    with closing(HttpClient(base_url)) as client:
        token = login_token(client)
        fields = [("username", owner.username), ("password", digest(owner.password))]
        if case == "trim":
            fields[0] = ("username", "\t " + owner.username + " \r\n")
        elif case == "first_username":
            fields.append(("username", "does-not-exist"))
        elif case == "missing_username":
            fields = fields[1:]
        elif case == "missing_password":
            fields = fields[:1]
        elif case == "missing_both":
            fields = []
        response = client.request("POST", "/login", csrf=False, data=fields + [("_csrf", token)])
        assert response.status_code == 302
        location = urlsplit(response.headers["Location"])
        if case in ("trim", "first_username"):
            assert location.path == "/" and not location.query
            assert client.request("GET", "/whoami").json() == {"username": owner.username, "role": "USER"}
        else:
            assert location.path == "/login" and location.query == "error"
            assert_unauthenticated(client.request("GET", "/whoami"))


@pytest.mark.parametrize("administrative", [False, True])
def test_null_password_is_invalid_without_revocation(admin, accounts, administrative):
    owner = accounts.create()
    actor = admin if administrative else owner.client
    route = "/admin/update-user-password" if administrative else "/update-password"
    payload = {"newPassword": None}
    if administrative:
        payload["username"] = owner.username
    response = actor.request("PUT", route, json=payload)
    assert response.status_code == 400
    assert response.text == "Invalid user or password"
    assert_active(owner.client)
    accounts.login(owner.username, owner.password)


@pytest.mark.parametrize("payload", [{}, {"username": None}])
def test_missing_delete_username_is_invalid(admin, payload):
    response = admin.request("DELETE", "/admin/delete-user", json=payload)
    assert response.status_code == 400
    assert response.text == "Invalid user or deletion failed"
    assert_active(admin)
