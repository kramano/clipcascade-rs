"""Correct behavior: a STOMP 1.2 CRLF may span WebSocket messages.

Pinned Java's Spring 6.2.9 rejects a partial CRLF blank header line; Rust must
buffer it. This regression uses the same portable replay executor, without xfail.
"""
from pathlib import Path

import pytest

from tests.support.protocol_replay import execute
from tests.support.protocol_scenarios import load


@pytest.mark.parametrize("filename", ["p2s-v1-crlf-split.json", "p2s-v1-generated-crlf-split.json"])
def test_crlf_header_terminator_split(admin, base_url, filename):
    path = Path(__file__).resolve().parents[1] / "corpus/regressions" / filename
    execute(load(path), admin, base_url)
