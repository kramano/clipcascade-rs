"""Revocation boundaries: established peers and HTTP requests awaiting completion."""
from contextlib import closing
import secrets

import pytest
import websocket

from tests.support.client import digest
from tests.support.p2p_client import joined, signal
from tests.support.p2p_upgrade import PendingUpgrade

ACTIONS = ["current", "user", "self-user", "global", "password", "admin-password", "disable", "enable-again", "rename", "delete"]


def mutate(action, owner, admin, accounts):
    if action == "current":
        return owner.client.request("POST", "/logout")
    if action in ("user", "self-user", "global"):
        actor = owner.client if action == "self-user" else admin
        path = {"user": "/admin/logout-user-session", "self-user": "/logout-session",
                "global": "/admin/logout-all-sessions"}[action]
        return actor.request("DELETE", path, json={"username": owner.username})
    if action in ("password", "admin-password"):
        password = secrets.token_urlsafe(24)
        actor = owner.client if action == "password" else admin
        path = "/update-password" if action == "password" else "/admin/update-user-password"
        response = actor.request("PUT", path, json={"username": owner.username, "newPassword": digest(password)})
        owner.password = password
        return response
    if action in ("disable", "enable-again"):
        return admin.request("PUT", "/admin/toggle-user-status", json={"username": owner.username, "enabled": action == "enable-again"})
    if action == "rename":
        new_name = owner.username + "_renamed"
        response = admin.request("PUT", "/admin/update-username", json={"oldUsername": owner.username, "newUsername": new_name})
        # The mutable-name fixture deletes the final account name.
        if response.status_code == 200:
            owner.username = new_name
        return response
    return accounts.delete(owner)


@pytest.mark.parametrize("action", ACTIONS)
def test_revoke_open_and_pending_upgrade(admin, accounts, connect, restore_admin, action, request):
    owner = request.getfixturevalue("renamable_account") if action == "rename" else accounts.create()
    foreign = accounts.create()
    sibling_http = accounts.login(owner.username, owner.password)
    a = joined(connect, owner.client)
    b = joined(connect, sibling_http, [a])
    outsider = joined(connect, foreign.client)
    with closing(PendingUpgrade(owner.client)) as pending:
        response = mutate(action, owner, admin, accounts)
        assert response.status_code == (302 if action == "current" else 200)
        a.closed(1008, members=[a, b])
        if action == "current":
            b.listed([b])
            signal(b, b, payload="sibling-survives")
        else:
            b.closed(1008, members=[a, b])
        pending.rejected()
        with pytest.raises(websocket.WebSocketBadStatusException) as caught:
            connect(owner.client)
        assert caught.value.status_code in (302, 401, 403)
        if action == "global":
            outsider.closed(1008)
        else:
            signal(outsider, outsider, payload="foreign-survives")
            outsider.silent()
        if action not in ("delete", "disable"):
            fresh = joined(connect, accounts.login(owner.username, owner.password), [b] if action == "current" else [])
            assert fresh.id not in (a.id, b.id)
            fresh.send({"type": "OFFER", "toPeerId": a.id, "data": "revoked-target"})
            signal(fresh, fresh, payload="fresh")
            fresh.silent()
