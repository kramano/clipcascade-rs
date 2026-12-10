"""Independent HTTP-to-P2P checks across policy, restart and revocation."""
from contextlib import ExitStack, closing

import pytest

from tests.support.client import HttpClient
from tests.support.p2p_client import Peer, joined, signal
from tests.support.p2p_fixtures import validate_profile
from tests.sessions.test_restart import active, revoked, create


@pytest.mark.parametrize("persistent", [False, True])
def test_login_lock_does_not_revoke_peer_and_restart_preserves_only_durable_cookie(
    session_server, persistent
):
    server = session_server(persistent=persistent)
    with ExitStack() as stack:
        def client():
            return stack.enter_context(closing(HttpClient(server.base_url)))

        def connect(http):
            return stack.enter_context(closing(Peer(http)))

        admin = client().login("admin", server.admin_password)
        validate_profile(admin)
        name, password = create(admin)
        owner = client().login(name, password)
        peer = joined(connect, owner)
        contender = client()
        # The default policy admits 30 attempts before blocking the next one.
        # Every response is the synchronization boundary; no scheduler sleeps.
        for _ in range(30):
            contender.login(name, "wrong", success=False)
        contender.login(name, password, success=False)
        signal(peer, peer, payload="locked-account-existing-session")
        result = admin.request("PUT", "/admin/unlock-user", json={"username": name})
        assert (result.status_code, result.text) == (200, "User unlocked successfully")
        contender.login(name, password)
        signal(peer, peer, payload="unlock-preserves-peer")
        old_uuid = peer.id
        server.restart()
        if persistent:
            active(owner, name)
        else:
            revoked(owner)
            owner.login(name, password)
        fresh = joined(connect, owner)
        assert fresh.id != old_uuid
        fresh.send({"type": "OFFER", "toPeerId": old_uuid, "fromPeerId": fresh.id})
        signal(fresh, fresh, payload="old-generation-inert")
        fresh.silent()
        assert owner.request("POST", "/logout").status_code == 302
        fresh.closed(1008)
        server.restart()
        revoked(owner)
