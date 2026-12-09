"""Keep transport-close handling strict when probing a revoked upgrade."""
from unittest.mock import Mock

import pytest
import websocket

from tests.support.client import assert_connect_rejected


@pytest.mark.parametrize("operation", ["send_binary", "recv_data"])
@pytest.mark.parametrize("error", [ConnectionResetError, BrokenPipeError,
                                   websocket.WebSocketConnectionClosedException])
def test_late_connect_accepts_transport_close(operation, error):
    ws = Mock()
    getattr(ws, operation).side_effect = error("closed")
    assert_connect_rejected(ws, "localhost")


def test_late_connect_accepts_close_frame():
    ws = Mock()
    ws.recv_data.return_value = (websocket.ABNF.OPCODE_CLOSE, b"")
    assert_connect_rejected(ws, "localhost")


@pytest.mark.parametrize("opcode", [websocket.ABNF.OPCODE_TEXT, websocket.ABNF.OPCODE_BINARY])
def test_late_connect_rejects_connected_frame(opcode):
    ws = Mock()
    ws.recv_data.return_value = (opcode, b"CONNECTED\nversion:1.2\n\n\0")
    with pytest.raises(AssertionError, match="Revoked socket"):
        assert_connect_rejected(ws, "localhost")


@pytest.mark.parametrize("operation", ["send_binary", "recv_data"])
@pytest.mark.parametrize("error", [websocket.WebSocketTimeoutException, OSError])
def test_late_connect_does_not_hide_timeout_or_other_io_error(operation, error):
    ws = Mock()
    getattr(ws, operation).side_effect = error("not evidence of closure")
    with pytest.raises(error):
        assert_connect_rejected(ws, "localhost")
