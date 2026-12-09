"""Inclusive admission limits and slot release, configured in the actual process."""
import pytest
from tests.support.p2p_client import joined, signal


@pytest.mark.parametrize("release", ["disconnect", "revoke"])
def test_caps_and_released_slots(request, admin, accounts, connect, release):
    global_cap = request.config.getoption("--p2p-global-cap")
    user_cap = request.config.getoption("--p2p-user-cap")
    owner, foreign = accounts.create(), accounts.create()
    if global_cap == 0:
        connect(owner.client).closed(1008)
        connect(foreign.client).closed(1008)
        return
    cap = min(value for value in (global_cap, user_cap) if value >= 0)
    peers = []
    for _ in range(cap):
        peers.append(joined(connect, owner.client, peers))
    connect(owner.client).closed(1008)
    # Rejected connections may still trigger an unchanged full snapshot on Java.
    # Consume exactly that optional notification before the next observed barrier.
    from tests.support.p2p_scenarios import drain_lists
    drain_lists(peers, peers)
    if global_cap >= 0 and cap == global_cap:
        connect(foreign.client).closed(1008)
    else:
        outsider = joined(connect, foreign.client)
        signal(outsider, outsider)
        outsider.close()
    if release == "disconnect":
        removed = peers.pop()
        removed.close()
        for peer in peers:
            peer.listed(peers)
        replacement_http = owner.client
    else:
        assert admin.request("DELETE", "/admin/logout-user-session", json={"username": owner.username}).status_code == 200
        for peer in peers:
            peer.closed(1008, members=peers)
        peers = []
        replacement_http = accounts.login(owner.username, owner.password)
    replacement = joined(connect, replacement_http, peers)
    signal(replacement, replacement)


def test_concurrent_admission_does_not_exceed_caps(request, accounts):
    from concurrent.futures import ThreadPoolExecutor
    from contextlib import ExitStack, closing
    from threading import Barrier, Lock
    import json
    from tests.support.client import HttpClient
    from tests.support.p2p_client import Peer, PeerClosed
    from tests.support.p2p_scenarios import drain_lists
    global_cap = request.config.getoption("--p2p-global-cap")
    user_cap = request.config.getoption("--p2p-user-cap")
    cap = min(value for value in (global_cap, user_cap) if value >= 0)
    owner = accounts.create()
    cookie = owner.client.websocket_cookie()
    barrier = Barrier(cap + 2)
    ownership = Lock()
    with ExitStack() as stack:
        def upgrade():
            with closing(HttpClient(owner.client.base_url)) as http:
                barrier.wait(timeout=5)
                peer = Peer(http, cookie=cookie)
                with ownership:
                    stack.callback(peer.close)
                try:
                    peer.assigned()
                    return peer, True
                except PeerClosed as error:
                    assert error.code == 1008
                    return peer, False
                except BaseException:
                    peer.close()
                    raise
        with ThreadPoolExecutor(max_workers=cap + 2) as pool:
            results = list(pool.map(lambda _: upgrade(), range(cap + 2)))
        admitted = [peer for peer, accepted in results if accepted]
        assert len(admitted) <= cap, "Concurrent admission exceeded capacity"
        # Join notifications represent intermediate prefixes; do not impose list order.
        for peer in admitted:
            while True:
                msg = json.loads(peer.text())
                assert msg.get("type") == "PEER_LIST"
                values = msg["peers"]
                assert peer.id in values and len(values) == len(set(values))
                assert set(values) <= {member.id for member in admitted}
                if set(values) == {member.id for member in admitted}:
                    break
        drain_lists(admitted, admitted)
        # Transient pending upgrades may be rejected; after they settle all slots
        # must be usable again. Do not require which concurrent caller wins.
        while len(admitted) < cap:
            def connect(http):
                peer = Peer(http)
                stack.callback(peer.close)
                return peer
            admitted.append(joined(connect, owner.client, admitted))
