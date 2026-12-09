"""Run ALONE on a disposable server: this disables its only administrator."""
import os
from contextlib import closing

from tests.support.client import HttpClient
from tests.contract.test_http_sessions import assert_active, assert_revoked


def test_admin_self_rename_enable_and_disable(admin, base_url, request):
    old_name = request.config.getoption("--admin-user")
    new_name = old_name + "_renamed"
    password = os.environ["CC_TEST_ADMIN_PASSWORD"]
    with closing(HttpClient(base_url)) as sibling:
        sibling.login(old_name, password)
        response = admin.request("PUT", "/admin/update-username", json={
            "oldUsername": old_name, "newUsername": new_name})
        assert (response.status_code, response.text) == (200, "Username updated successfully")
        assert_revoked(admin)
        assert_revoked(sibling)
    with closing(HttpClient(base_url)) as renamed, closing(HttpClient(base_url)) as old:
        old.login(old_name, password, success=False)
        renamed.login(new_name, password)
        assert renamed.request("GET", "/whoami").json() == {"username": new_name, "role": "ADMIN"}
        response = renamed.request("PUT", "/admin/toggle-user-status", json={"username": new_name, "enabled": True})
        assert (response.status_code, response.text) == (200, "User enabled successfully")
        assert_revoked(renamed)
        renamed.login(new_name, password)
        assert_active(renamed)
        response = renamed.request("PUT", "/admin/toggle-user-status", json={"username": new_name, "enabled": False})
        assert (response.status_code, response.text) == (200, "User disabled successfully")
        assert_revoked(renamed)
        renamed.login(new_name, password, success=False)
