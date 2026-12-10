"""Correctness regression: pinned Java forwards an unauthenticated sender claim."""
import json
import pytest
from tests.support.p2p_client import joined

@pytest.mark.parametrize("kind", ["OFFER", "ANSWER", "ICE_CANDIDATE"])
@pytest.mark.parametrize("sender_field", ["absent", None, "forged", {"not": "identity"}])
def test_canonical_sender_identity(accounts, connect, kind, sender_field):
    owner = accounts.create()
    a = joined(connect, owner.client)
    b = joined(connect, owner.client, [a])
    for target in (a, b):
        value = {"type": kind, "toPeerId": target.id, "data": [None, True, 9, "é😀\u0000"],
                 "offer": {"sdp": "opaque\r\n"}, "answer": False, "candidate": [1, {}]}
        if sender_field != "absent":
            value["fromPeerId"] = sender_field
        wire = json.dumps(value, ensure_ascii=False, indent=2) + "  "
        a.send(wire)
        expected = dict(value, fromPeerId=a.id)
        assert json.loads(target.text()) == expected
    a.silent()
    b.silent()


