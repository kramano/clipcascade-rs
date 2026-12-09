"""Small symbolic lifecycle/routing grammar, independent of either server core."""
from contextlib import ExitStack
import hashlib
import json
from pathlib import Path

import websocket

from tests.support.fixtures import account_scope
from tests.support.p2p_client import Peer, joined, signal


def drain_lists(peers, members):
    """A rejected upgrade may cause redundant snapshots; never swallow signaling."""
    for peer in peers:
        while True:
            try:
                msg = json.loads(peer.text(0.1))
            except websocket.WebSocketTimeoutException:
                break
            assert msg.get("type") == "PEER_LIST"
            assert set(msg["peers"]) == {member.id for member in members}
            assert len(msg["peers"]) == len(members)


def validate(scenario):
    if not isinstance(scenario, dict) or set(scenario) != {"version", "actions"} or type(scenario["version"]) is not int or scenario["version"] != 1:
        raise ValueError("Expected P2P symbolic scenario version 1")
    actions = scenario["actions"]
    if not isinstance(actions, list) or not 1 <= len(actions) <= 16:
        raise ValueError("Scenario must contain 1..16 actions")
    for action in actions:
        if not isinstance(action, list) or len(action) != 3:
            raise ValueError("Action must be [operation, peer slot, target slot]")
        op, source, target = action
        if op not in ("connect", "disconnect", "route", "unknown", "stale"):
            raise ValueError("Unknown operation")
        if type(source) is not int or type(target) is not int or not 0 <= source < 4 or not 0 <= target < 4:
            raise ValueError("Peer slots must be symbolic integers 0..3")
    return scenario


def load(path):
    return validate(json.loads(Path(path).read_text()))


def execute(scenario, admin, base_url, artifact_dir):
    validate(scenario)
    wire = json.dumps(scenario, indent=2) + "\n"
    fingerprint = hashlib.sha256(wire.encode()).hexdigest()[:16]
    (artifact_dir / ("scenario-" + fingerprint + ".json")).write_text(wire)
    # Each call (including Hypothesis shrink/retry) owns fresh accounts and sockets.
    with account_scope(admin, base_url) as accounts, ExitStack() as stack:
        owners = [accounts.create(), accounts.create()]
        clients, stale = {}, {}
        seen = set()
        def connect(http):
            peer = Peer(http)
            stack.callback(peer.close)
            return peer
        def members(slot):
            return [peer for key, peer in clients.items() if key // 2 == slot // 2]
        try:
            for index, (op, source, target) in enumerate(scenario["actions"]):
                if op == "connect" and source not in clients:
                    peer = joined(connect, owners[source // 2].client, members(source))
                    assert peer.id not in seen
                    seen.add(peer.id)
                    clients[source] = peer
                elif op == "disconnect" and source in clients:
                    peer = clients.pop(source)
                    stale[source] = peer.id
                    peer.close()
                    for survivor in members(source):
                        survivor.listed(members(source))
                elif op in ("route", "unknown", "stale") and source in clients:
                    sender = clients[source]
                    target_id = stale.get(target) if op == "stale" else clients[target].id if target in clients else None
                    value = {"type": "UNKNOWN" if op == "unknown" else "OFFER", "toPeerId": target_id,
                             "fromPeerId": "symbolic-untrusted", "data": {"step": index}}
                    wire = sender.send(value)
                    eligible = op == "route" and target in clients and source // 2 == target // 2
                    if eligible:
                        assert clients[target].text() == wire
                    # Same-socket ordered probe bounds the positive processing boundary.
                    signal(sender, sender, payload={"barrier": index})
                    for peer in clients.values():
                        peer.silent(0.1)
        except BaseException:
            (artifact_dir / "scenario.json").write_text(json.dumps(scenario, indent=2) + "\n")
            raise
