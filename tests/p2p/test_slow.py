"""Real 40s scheduler / >120s stale-pong observations; no timer bypass."""
import json
import select
import time

import websocket

from tests.support.p2p_client import PeerClosed, joined, signal


def test_real_ping_cadence_and_stale_pong(accounts, connect, artifact_dir):
    owner = accounts.create()
    responsive = joined(connect, owner.client)
    stale = joined(connect, owner.client, [responsive])
    # Only explicit pong on responsive; recv_frame never generates automatic pong.
    began = time.monotonic()
    pings = {"responsive": [], "stale": []}
    close_elapsed = None
    close_code = None
    deadline = began + 170
    try:
        while time.monotonic() < deadline:
            readable, _, _ = select.select([responsive.ws.sock, stale.ws.sock], [], [], 1)
            for peer, label in ((responsive, "responsive"), (stale, "stale")):
                if peer.ws.sock not in readable:
                    continue
                try:
                    frame = peer.frame(2)
                except PeerClosed as error:
                    assert label == "stale", "Pong-responsive peer was closed"
                    close_elapsed = time.monotonic() - began
                    close_code = error.code
                    break
                assert frame.opcode == websocket.ABNF.OPCODE_PING
                pings[label].append(time.monotonic() - began)
                if label == "responsive":
                    peer.ws.pong(frame.data)
            if close_elapsed is not None:
                break
        assert close_code == 1001, "Stale pong must close with GOING_AWAY"
        assert 120 < close_elapsed <= 165, "Stale timeout must be >120s plus one 40s scheduler tick"
        for times in pings.values():
            assert len(times) >= 3
            assert all(36 <= right - left <= 44 for left, right in zip(times, times[1:])), "Ping cadence differs from 40 seconds"
        responsive.listed([responsive])
        signal(responsive, responsive, payload="pong-survivor")
    finally:
        (artifact_dir / "heartbeat.json").write_text(json.dumps({"pings_seconds": pings,
            "close_seconds": close_elapsed, "close_code": close_code,
            "elapsed_seconds": time.monotonic() - began}, indent=2) + "\n")
