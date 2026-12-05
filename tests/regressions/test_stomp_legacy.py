"""Legacy-version rules violated by pinned Java; assertions are language-neutral.

Java 3.5.1 rejects interior literal CR in both legacy versions and a nonempty
SUBSCRIBE body in 1.0. See STOMP 1.1 Value Encoding / Augmented BNF and STOMP 1.0
SUBSCRIBE semantics. These cases intentionally remain outside the passing shared
compatibility subset; do not turn them into expected ERROR assertions.
"""
import json

import pytest

from tests.contract.test_contract import json_message


@pytest.mark.parametrize("version", ["1.0", "1.1"])
def test_literal_carriage_return_in_legacy_subscription_id(accounts, legacy_sockets, version):
    sender = legacy_sockets(accounts.create().client, version=version)
    sender.send("UNSUBSCRIBE", {"id": "clipboard"})
    # Independent wire fixture: before 1.2, CR is literal data, not a backslash-r escape.
    sender.ws.send_binary(b"SUBSCRIBE\nid:clip\rboard\ndestination:/user/queue/cliptext\nack:auto\n\n\x00")
    sender.send_json({"payload": "literal carriage return"})
    frame = sender.message()
    assert frame.headers["subscription"] == "clip\rboard"
    assert json.loads(frame.body)["payload"] == "literal carriage return"


def test_version_10_subscribe_ignores_body(accounts, legacy_sockets):
    sender = legacy_sockets(accounts.create().client, version="1.0")
    sender.send("UNSUBSCRIBE", {"id": "clipboard"})
    # STOMP 1.0 explicitly says the SUBSCRIBE body is ignored.
    sender.ws.send_binary(b"SUBSCRIBE\nid:clipboard\ndestination:/user/queue/cliptext\n"
                          b"ack:auto\ncontent-length:3\n\nx\x00y\x00")
    sender.send_json({"payload": "after ignored subscribe body"})
    assert json_message(sender)["payload"] == "after ignored subscribe body"


