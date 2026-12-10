"""Runner failure gates; real clipboard/crypto interoperability is a separate smoke."""
import signal
import subprocess
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

import pytest

from tools.p2p_client_e2e import run


@pytest.mark.parametrize("statuses", [[200, 302], [302, 200], [200, 200], []])
def test_restart_rejects_surviving_or_missing_sessions(statuses):
    with pytest.raises(AssertionError):
        run.require_restart_denial(statuses)
    run.require_restart_denial([302, 302])


def test_forced_shutdown_is_a_failure():
    with pytest.raises(AssertionError):
        run.require_clean_shutdown({"shutdown_clean": False, "forced_kill": True})


def test_owned_server_resumes_after_suspended_check_failure():
    process = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
    try:
        with pytest.raises(RuntimeError, match="fixture failure"):
            with run.suspended(process):
                # The context only yields after waitpid acknowledges SIGSTOP.
                raise RuntimeError("fixture failure")
        process.terminate()
        process.wait(timeout=5)  # SIGTERM would remain pending if still stopped.
        assert process.returncode == -signal.SIGTERM
    finally:
        if process.poll() is None:
            process.send_signal(signal.SIGCONT)
            process.kill()
            process.wait(timeout=5)


def test_cleanup_docker_failure_still_stops_server_and_removes_private_data(tmp_path, monkeypatch):
    h = run.Harness.__new__(run.Harness)
    calls = []
    h.server = SimpleNamespace(send_signal=lambda sig: calls.append(("signal", sig)))
    h.args = SimpleNamespace(server="rust")
    h.meta = {"result": "passed"}
    h.port = None
    h.log = None
    h.admin = None
    h.out = tmp_path
    h.prefix = "owned-network"
    h.runtime = tempfile.TemporaryDirectory(dir=tmp_path)
    h.private = Path(h.runtime.name)
    (h.private / "private-data").write_text("synthetic")
    h.clients = [SimpleNamespace(name="owned-a", process=None), SimpleNamespace(name="owned-b", process=None)]

    def docker(*args, **kwargs):
        calls.append(args)
        raise subprocess.TimeoutExpired("docker", 35)

    def stop(*args, **kwargs):
        calls.append(("stop",))
        return {"shutdown_clean": True, "forced_kill": False}

    h.docker = docker
    monkeypatch.setattr(run, "stop_server", stop)
    with pytest.raises(RuntimeError, match="cleanup failed"):
        h.cleanup()
    assert calls[:2] == [("signal", signal.SIGCONT), ("stop",)]
    assert ("rm", "-f", "owned-a") in calls and ("rm", "-f", "owned-b") in calls
    assert ("network", "rm", "owned-network") in calls
    assert not h.private.exists()
    assert h.meta["result"] == "failed-cleanup"
    assert not h.meta["containers_removed"]
    assert (tmp_path / "run.json").is_file()


def test_image_waits_past_previous_clipboard_pixels(monkeypatch):
    previous, current = b'old pixels', b'new pixels'
    samples = iter([b'text', b'\x89PNG\r\n\x1a\nold', b'\x89PNG\r\n\x1a\nnew'])
    observed = []
    client = SimpleNamespace(paste=lambda mime: next(samples))

    def decode(client, raw):
        observed.append(raw)
        return current if raw.endswith(b'new') else previous

    monkeypatch.setattr(run, 'decoded_pixels', decode)
    monkeypatch.setattr(run.time, 'sleep', lambda _: None)
    run.wait_for_pixels(client, current)
    assert len(observed) == 2
