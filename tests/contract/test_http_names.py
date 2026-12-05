"""Unicode account-name behavior observed through the shared HTTP API."""
import secrets
from contextlib import closing

import pytest

from tests.support.client import HttpClient, digest

pytestmark = [pytest.mark.contract, pytest.mark.http]


@pytest.mark.parametrize("names", [("Straße", "STRASSE"), ("σ", "ς")])
def test_unicode_case_equivalent_names_stay_reserved(admin, base_url, names):
    prefix = "contract_" + secrets.token_hex(8) + "_"
    original, variant = (prefix + name for name in names)
    password = secrets.token_urlsafe(24)
    created = []

    def register(username, secret):
        response = admin.request("POST", "/admin/register-user", json={
            "username": username, "password": digest(secret), "role": "USER", "enabled": True,
        })
        if response.status_code == 200:
            created.append(username)
        return response

    try:
        response = register(original, password)
        assert response.status_code == 200, response.text
        response = register(variant, "not-installed")
        assert response.status_code == 400
        assert response.text == "User already exists or invalid user"
        with closing(HttpClient(base_url)) as client:
            client.login(original, password)
        response = admin.request("DELETE", "/admin/delete-user", json={"username": original})
        assert response.status_code == 200, response.text
        created.remove(original)
        response = register(variant, "not-installed")
        assert response.status_code == 400
        assert response.text == "User already exists or invalid user"
    finally:
        for username in reversed(created):
            response = admin.request("DELETE", "/admin/delete-user", json={"username": username})
            assert response.status_code == 200, response.text
