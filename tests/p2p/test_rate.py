"""Real token consumption, empty bypass, per-socket isolation and refill."""
import json
import time

from tests.support.p2p_client import joined, signal


def test_rate_boundary_and_refill(request, accounts, connect):
    rate = request.config.getoption("--p2p-rate")
    owner = accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, owner.client, [a])
    for _ in range(8):
        a.send("")
        a.send(b"", binary=True)
    signal(a, a, payload="empty-does-not-charge")
    burst = {"type": "OFFER", "toPeerId": a.id, "data": "burst", "fromPeerId": a.id}
    a.send(burst)
    if rate <= 0:
        assert json.loads(a.text()) == burst
    else:
        a.silent(0.25)
    signal(b, b, payload="independent-bucket")
    time.sleep(1.1)
    a.send({"type": "UNKNOWN"})
    a.send(burst)
    if rate <= 0:
        assert json.loads(a.text()) == burst
    else:
        a.silent(0.25)
    time.sleep(1.1)
    signal(a, a, payload="refilled")
    if rate > 0:
        # Malformed nonempty frames are dropped before parse when the bucket is empty.
        a.send("{")
        a.silent(0.25)
        time.sleep(1.1)
    a.send("{")
    a.closed(1011)
    b.listed([b])
    fresh = joined(connect, owner.client, [b])
    signal(fresh, fresh, payload="fresh-bucket")


def test_nonempty_shapes_and_binary_charge(request, accounts, connect):
    rate = request.config.getoption("--p2p-rate")
    for frame, binary in [("{}", False), ("null", False), (" ", False), (b"[]", True)]:
        a = joined(connect, accounts.create().client)
        a.send(frame, binary=binary)
        probe = {"type": "ANSWER", "toPeerId": a.id, "data": "charged", "fromPeerId": a.id}
        a.send(probe)
        if rate <= 0:
            assert json.loads(a.text()) == probe
        else:
            a.silent(0.25)
            time.sleep(1.1)
            signal(a, a, payload="refill-after-shape")
        a.close()
