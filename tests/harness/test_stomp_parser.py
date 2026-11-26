import pytest

from tests.support.client import StompParser, encode_frame


def test_binary_stream_at_every_split():
    wire = b"\n\r\n" + encode_frame("MESSAGE", {"x": "a:b\\c\nd"}, b"\x00\xffhello\x00") + encode_frame("RECEIPT")
    for split in range(len(wire) + 1):
        parser = StompParser()
        frames = parser.feed(wire[:split]) + parser.feed(wire[split:])
        assert [(f.command, f.body) for f in frames] == [("MESSAGE", b"\x00\xffhello\x00"), ("RECEIPT", b"")]
        assert frames[0].headers["x"] == "a:b\\c\nd"
        assert parser.buffer == b""


def test_crlf_no_length_and_first_duplicate_header():
    frames = StompParser().feed(b"MESSAGE\r\nx:first\r\nx:second\r\n\r\nhello\0")
    assert frames[0].headers == {"x": "first"}
    assert frames[0].body == b"hello"


@pytest.mark.parametrize("wire", [b"MESSAGE\ncontent-length:-1\n\nx\0", b"MESSAGE\ncontent-length:1\n\nxy"])
def test_reject_invalid_length_or_terminator(wire):
    with pytest.raises(ValueError):
        StompParser().feed(wire)
