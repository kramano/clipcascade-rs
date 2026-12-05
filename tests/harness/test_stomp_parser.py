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


@pytest.mark.parametrize("version,value", [("1.0", r"a\cb"), ("1.1", "a:b"), ("1.2", "a:b")])
def test_version_specific_escape_fixture(version, value):
    # Independent hand-authored fixture, not encoder output.
    frames = StompParser(version).feed(b"MESSAGE\nx:a\\cb\ncontent-length:7\n\n\xf0\x9f\x8c\x8d\x00ab\x00")
    assert frames[0].headers["x"] == value
    assert frames[0].body == "🌍".encode() + b"\x00ab"


def test_version_10_encoder_keeps_literal_backslashes():
    assert encode_frame("SEND", {"x": r"a\cb"}, b"", version="1.0") == (
        b"SEND\nx:a\\cb\ncontent-length:0\n\n\x00")


def test_version_11_rejects_version_12_carriage_return_escape():
    with pytest.raises(ValueError, match="Invalid STOMP escape"):
        StompParser("1.1").feed(b"MESSAGE\nx:a\\rb\n\n\x00")
    assert StompParser("1.2").feed(b"MESSAGE\nx:a\\rb\n\n\x00")[0].headers == {"x": "a\rb"}


@pytest.mark.parametrize("version", ["1.0", "1.1"])
def test_legacy_versions_preserve_literal_carriage_returns(version):
    wire = b"MESSAGE\nx:a\rb\r\n\n\x00"
    assert StompParser(version).feed(wire)[0].headers == {"x": "a\rb\r"}
    assert encode_frame("MESSAGE", {"x": "a\rb\r"}, version=version) == wire


@pytest.mark.parametrize("wire", [b"MESSAGE\ncontent-length:-1\n\nx\0", b"MESSAGE\ncontent-length:1\n\nxy"])
def test_reject_invalid_length_or_terminator(wire):
    with pytest.raises(ValueError):
        StompParser().feed(wire)


def test_encoder_preserves_ordered_duplicate_headers():
    assert encode_frame("CONNECT", [("x-clipcascade-binary", "ccb1"),
                                     ("x-clipcascade-binary", "unknown")]) == (
        b"CONNECT\nx-clipcascade-binary:ccb1\nx-clipcascade-binary:unknown\n\n\x00")
