"""P2P harness failure controls; no real server needed or implicitly selected."""
import argparse
import os
import signal
import subprocess
import sys
import time

import pytest

from tools.run_reference_p2p import configuration, selection, verify_report, wait_ready
from tests.support.p2p_fixtures import validate_profile
from tests.support.p2p_scenarios import validate


def args(**kwargs):
    return argparse.Namespace(suite="fixed", global_cap=-1, user_cap=-1, rate=-1, **kwargs)


def test_process_settings_select_p2p():
    settings = configuration(args())
    assert settings["CC_P2P_ENABLED"] == "true"
    assert settings["CC_SESSION_PERSISTENCE_ENABLED"] == "false"
    assert settings["CC_P2P_STUN_URL"] == "stun:contract.invalid:3478"
    assert settings["CC_ALLOWED_ORIGINS"] == "https://p2p.contract.invalid"


@pytest.mark.parametrize("field,value", [("global_cap", -2), ("user_cap", -3), ("rate", 1)])
def test_invalid_or_mismatched_configuration(field, value):
    config = args()
    setattr(config, field, value)
    with pytest.raises(ValueError):
        configuration(config)


def test_p2p_selection_is_separate_from_p2s():
    from tools.runner_support import contract_selection
    assert "tests/p2p" not in contract_selection("all")
    assert all(path.startswith("tests/p2p/") for path in selection("all"))
    assert "tests/p2p/test_slow.py" in selection("all")
    with pytest.raises(KeyError):
        selection("unknown")


@pytest.mark.parametrize("runner", ["run_reference_p2p.py", "run_rust_p2p.py"])
@pytest.mark.parametrize("option", ["--profile=unknown", "--profile=p2p-durable-sessions", "--suite=unknown"])
def test_unknown_cli_values_fail(option, runner):
    result = subprocess.run([sys.executable, "tools/" + runner, option], capture_output=True, text=True, timeout=15)
    assert result.returncode == 2
    assert "invalid choice" in result.stderr


@pytest.mark.parametrize("body", ["<testsuites/>",
    '<testsuite><testcase classname="tests.p2p.test_fixed" name="other"/></testsuite>',
    '<testsuite><testcase classname="tests.p2p.test_fixed" name="ok"><skipped/></testcase></testsuite>',
    '<testsuite><testcase classname="tests.p2p.test_fixed" name="ok"><failure/></testcase></testsuite>'])
def test_invalid_junit_is_not_success(tmp_path, body):
    path = tmp_path / "report.xml"
    path.write_text(body)
    with pytest.raises(RuntimeError):
        verify_report(path, ["tests/p2p/test_fixed.py::ok"])


def test_complete_junit_and_missing_case(tmp_path):
    path = tmp_path / "report.xml"
    path.write_text('<testsuite><testcase classname="tests.p2p.test_fixed" name="ok"/></testsuite>')
    assert verify_report(path, ["tests/p2p/test_fixed.py::ok"])["tests"] == 1
    with pytest.raises(RuntimeError, match="Incomplete"):
        verify_report(path, ["tests/p2p/test_fixed.py::ok", "tests/p2p/test_fixed.py::missing"])


@pytest.mark.parametrize("mode,stun", [("P2S", "stun:contract.invalid:3478"), ("P2P", "wrong")])
def test_wrong_effective_profile_fails(mode, stun):
    class Response:
        def __init__(self, body):
            self.body = body
        def json(self):
            return self.body
    class Client:
        def request(self, method, path):
            return Response({"mode": mode} if path == "/server-mode" else {"url": stun})
    with pytest.raises(AssertionError):
        validate_profile(Client())


@pytest.mark.parametrize("scenario", [{}, {"version": 1, "actions": []},
    {"version": 1, "actions": [["route", "runtime-uuid", 0]]},
    {"version": 1, "actions": [["connect", 0, 4]]},
    {"version": 1, "actions": [["bad", 0, 0]]}])
def test_replay_rejects_nonportable_input(scenario):
    with pytest.raises(ValueError):
        validate(scenario)


def test_startup_exit_is_error():
    with subprocess.Popen([sys.executable, "-c", "pass"]) as process:
        process.wait(timeout=5)
        with pytest.raises(RuntimeError, match="exited"):
            wait_ready(process, "http://127.0.0.1:1", timeout=1)


def test_startup_deadline_is_error():
    with subprocess.Popen([sys.executable, "-c", "import time; time.sleep(10)"]) as process:
        try:
            with pytest.raises(TimeoutError):
                wait_ready(process, "http://127.0.0.1:1", timeout=0.1)
        finally:
            process.terminate()
            process.wait(timeout=5)


@pytest.mark.parametrize("interrupt", [False, True])
def test_pytest_child_reaped_on_timeout_or_interrupt(tmp_path, interrupt):
    pidfile = tmp_path / "child.pid"
    # Run the lifecycle helper in a separate parent so SIGTERM cannot kill pytest.
    source = '''
import os, signal, sys
from tools.run_reference_p2p import run_pytest
from tools.runner_support import interrupted
signal.signal(signal.SIGTERM, interrupted)
run_pytest([sys.executable, '-c', "import os,time,pathlib; pathlib.Path(" + repr(sys.argv[1]) + ").write_text(str(os.getpid())); time.sleep(60)"], os.environ.copy(), float(sys.argv[2]))
'''
    parent = subprocess.Popen([sys.executable, "-c", source, str(pidfile), "15" if interrupt else "0.5"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + 5
        while not pidfile.exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        assert pidfile.exists()
        child = int(pidfile.read_text())
        if interrupt:
            parent.send_signal(signal.SIGTERM)
        assert parent.wait(timeout=10) != 0
        with pytest.raises(ProcessLookupError):
            os.kill(child, 0)
    finally:
        if parent.poll() is None:
            parent.kill()
            parent.wait(timeout=5)


def test_manifest_checksum_is_mandatory(tmp_path):
    from tools.reference import load_reference, verify_artifact
    jar = tmp_path / "not-the-reference.jar"
    jar.write_bytes(b"untrusted jar")
    with pytest.raises(ValueError, match="differs"):
        verify_artifact(jar, load_reference())


def test_redirect_response_cannot_be_a_peer(monkeypatch):
    from types import SimpleNamespace
    from tests.support.p2p_client import Peer
    from tests.support.client import HttpClient
    import websocket
    closed = []
    fake = SimpleNamespace(handshake_response=SimpleNamespace(status=302), shutdown=lambda: closed.append(True))
    monkeypatch.setattr(websocket, "create_connection", lambda *args, **kwargs: fake)
    with pytest.raises(websocket.WebSocketBadStatusException) as caught:
        Peer(HttpClient("http://127.0.0.1:1"), cookie="")
    assert caught.value.status_code == 302 and closed == [True]


def test_upgrade_errors_do_not_expose_cookies(monkeypatch):
    from tests.support.p2p_client import Peer
    from tests.support.client import HttpClient
    import websocket
    def denied(*args, **kwargs):
        raise websocket.WebSocketBadStatusException("Set-Cookie: sensitive", status_code=403)
    monkeypatch.setattr(websocket, "create_connection", denied)
    with pytest.raises(websocket.WebSocketBadStatusException) as caught:
        Peer(HttpClient("http://127.0.0.1:1"), cookie="")
    assert str(caught.value) == "P2P upgrade rejected: HTTP 403"
    assert caught.value.resp_headers is None


@pytest.mark.parametrize("error", [BrokenPipeError, ConnectionResetError])
def test_observed_close_code_survives_failed_close_reply(error):
    import struct
    from types import SimpleNamespace
    import websocket
    from tests.support.p2p_client import Peer, PeerClosed
    class Transport:
        stopped = False
        def settimeout(self, value):
            pass
        def recv_frame(self):
            return SimpleNamespace(opcode=websocket.ABNF.OPCODE_CLOSE, data=struct.pack("!H", 1008))
        def send_close(self, code):
            raise error()
        def shutdown(self):
            self.stopped = True
    peer = Peer.__new__(Peer)
    peer.ws = Transport()
    with pytest.raises(PeerClosed) as caught:
        peer.frame()
    assert caught.value.code == 1008
    assert peer.ws.stopped
