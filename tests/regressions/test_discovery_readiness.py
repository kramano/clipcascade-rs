"""Ready-only discovery; pinned Java exposes connected but unsubscribed sessions.

The HTTP fallback must describe the same receive-ready membership as control
snapshots. A connection handshake alone does not authorize receiving clipboard.
This correct-behavior regression is deliberately outside the shared passing suite.
"""
from contextlib import ExitStack

from tests.contract.test_extended import BINARY, UPDATES, peers, snapshot
from tests.support.client import StompClient


def test_http_discovery_contains_only_receive_ready_connections(accounts):
    owner = accounts.create()
    with ExitStack() as stack:
        client = StompClient(owner.client, {BINARY: "ccb1", UPDATES: "1"})
        stack.callback(client.close)
        # CONNECTED establishes protocol readiness, not clipboard subscription.
        assert owner.client.request("GET", "/clipbinary/recipients").json() == {
            "format": "ccb1", "recipients": [],
        }
        client.subscribe(updates=False)
        ready = snapshot(client, count=1)
        assert peers(owner.client.request("GET", "/clipbinary/recipients").json()) == peers(ready)
        observer = StompClient(owner.client, {UPDATES: "1"})
        stack.callback(observer.close)
        observer.subscribe(updates=False)
        state = snapshot(observer, count=2)
        client.send("UNSUBSCRIBE", {"id": "clipboard"})
        current = snapshot(observer, count=1, after=state)
        assert peers(owner.client.request("GET", "/clipbinary/recipients").json()) == peers(current)
