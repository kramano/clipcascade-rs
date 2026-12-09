"""Correctness race probes: pinned Java can admit signaling after revocation."""
from contextlib import closing
import pytest
import websocket
from tests.p2p.test_revocation import ACTIONS, mutate
from tests.support.p2p_client import joined, signal


@pytest.mark.parametrize("action", ACTIONS)
def test_upgrade_racing_revocation(admin, accounts, connect, restore_admin, action, request, artifact_dir):
    """Allowed: HTTP denial, or pre-revoke assignment followed by 1008 close.

    A barrier overlaps client initiation with revoke; it cannot place a breakpoint
    inside server authentication. No post-response signaling probe may be delivered.
    """
    from concurrent.futures import ThreadPoolExecutor
    from threading import Barrier
    from tests.support.client import HttpClient
    from tests.support.p2p_client import Peer, PeerClosed
    import json
    import time

    evidence = {"version": 1, "action": action, "synchronization": [
        "start upgrade and revoke at client barrier", "await revoke HTTP response",
        "read any pre-revoke assignment", "send self OFFER after revoke response",
        "require HTTP denial or 1008 close, never OFFER"]}
    evidence_path = artifact_dir / ("race-" + action + ".json")
    evidence_path.write_text(json.dumps(evidence, indent=2) + "\n")
    owner = request.getfixturevalue("renamable_account") if action == "rename" else accounts.create()
    outsider = joined(connect, accounts.create().client)
    cookie = owner.client.websocket_cookie()
    barrier = Barrier(2)
    opened = []
    def upgrade():
        with closing(HttpClient(owner.client.base_url)) as client:
            barrier.wait(timeout=5)
            try:
                peer = Peer(client, cookie=cookie)
                opened.append(peer)
                return peer
            except websocket.WebSocketBadStatusException as error:
                assert error.status_code in (302, 401, 403)
                return None
    try:
        with ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(upgrade)
            barrier.wait(timeout=5)
            response = mutate(action, owner, admin, accounts)
            assert response.status_code == (302 if action == "current" else 200)
            peer = pending.result(timeout=10)
        if peer is not None:
            with closing(peer):
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline:
                    try:
                        msg = json.loads(peer.text(max(0.001, deadline - time.monotonic())))
                    except PeerClosed as error:
                        assert error.code == 1008
                        break
                    if msg.get("type") not in ("ASSIGNED_ID", "PEER_LIST"):
                        evidence["observed"] = "post-response signaling delivered"
                        evidence_path.write_text(json.dumps(evidence, indent=2) + "\n")
                        raise AssertionError("Post-revoke signaling was admitted")
                    if msg["type"] == "ASSIGNED_ID":
                        peer.id = msg["peerId"]
                        try:
                            peer.send({"type": "OFFER", "toPeerId": peer.id, "data": "after-revoke-response"})
                        except (websocket.WebSocketConnectionClosedException, BrokenPipeError, ConnectionResetError):
                            pass
                else:
                    raise AssertionError("Racing upgrade survived revocation")
    finally:
        for peer in opened:
            peer.close()
    if action == "global":
        outsider.closed(1008)
    else:
        signal(outsider, outsider, payload="foreign-survives-race")
        outsider.silent()
    evidence["observed"] = "rejected or revoked within deadline"
    evidence_path.write_text(json.dumps(evidence, indent=2) + "\n")
