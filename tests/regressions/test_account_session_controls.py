"""Correct account behavior deliberately not copied from the pinned Java server."""
from contextlib import closing

import pytest

from tests.support.client import HttpClient
from tests.contract.test_account_session_controls import rename_account  # noqa: F401
from tests.contract.test_http_sessions import assert_active


@pytest.mark.parametrize("target", ["missing", "wrong-case"])
def test_unknown_rename_is_a_client_error_without_side_effects(admin, rename_account, target):
    account = rename_account
    old_name = "contract_absent_account" if target == "missing" else account.username.upper()
    response = admin.request("PUT", "/admin/update-username", json={
        "oldUsername": old_name, "newUsername": account.username + "_new"})
    assert (response.status_code, response.text) == (400, "Invalid user or username")
    assert_active(account.client)
    assert_active(admin)


@pytest.mark.parametrize("edge", ["\t", "\0", "\r"])
def test_rename_must_not_create_an_unaddressable_login(admin, rename_account, base_url, edge):
    account = rename_account
    old_name = account.username
    new_name = edge + old_name + edge
    response = admin.request("PUT", "/admin/update-username", json={
        "oldUsername": old_name, "newUsername": new_name})
    if response.status_code == 200:
        # Preserve cleanup even while recording the reference defect.
        account.username = new_name
    assert (response.status_code, response.text) == (400, "Invalid user or username")
    assert_active(account.client)
    with closing(HttpClient(base_url)) as fresh:
        fresh.login(old_name, account.password)


def test_logout_wrong_case_is_rejected_instead_of_reporting_success(admin, rename_account):
    account = rename_account
    response = admin.request("DELETE", "/admin/logout-user-session", json={"username": account.username.upper()})
    assert (response.status_code, response.text) == (400, "User not found")
    assert_active(account.client)
