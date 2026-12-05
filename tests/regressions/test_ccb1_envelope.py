"""Reject malformed wire envelopes despite Jackson's permissive readTree.

CCB1 headers emitted/consumed by the stock clients are exactly one UTF-8 JSON
object. A second token and alternate encodings are not part of that wire format.
"""
import json
import struct

import pytest

from tests.contract.test_extended import (
    assert_no_clipboard_or_closed, connections, ready_pair, send_binary,
)


@pytest.mark.parametrize("encoding,trailer", [("utf-8", b"{}"), ("utf-8", b"garbage"),
                                              ("utf-16", b"")])
def test_ccb1_header_is_one_complete_utf8_json_object(accounts, connections, encoding, trailer):
    _, sender, target, _, target_id = ready_pair(accounts, connections)
    value = {"type": "text", "encrypted": True, "metadata": {"contentSizeBytes": 1}}
    header = json.dumps(value).encode(encoding) + trailer
    body = b"CCB1" + struct.pack(">I", len(header)) + header + b"opaque"
    send_binary(sender, body, target_id)
    target.assert_quiet()
    assert_no_clipboard_or_closed(sender)
