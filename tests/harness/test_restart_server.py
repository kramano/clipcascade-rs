"""Restart teardown must distinguish deliberate crashes from failed shutdowns."""
import importlib
import io
from pathlib import Path
import signal
import subprocess

import pytest


@pytest.mark.parametrize("crash", [False, True])
@pytest.mark.parametrize("outcome", ["running", "already-dead", "forced-kill"])
def test_restart_teardown_records_intent_and_rejects_unexpected_exit(monkeypatch, tmp_path, crash, outcome):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "tools"))
    module = importlib.import_module("restart_server")

    class Process:
        returncode = 17 if outcome == "already-dead" else None

        def poll(self):
            return self.returncode

        def terminate(self):
            if outcome != "forced-kill":
                self.returncode = 0

        def kill(self):
            self.returncode = -signal.SIGKILL

        def wait(self, timeout):
            if self.returncode is None:
                raise subprocess.TimeoutExpired("test-server", timeout)
            return self.returncode

    server = module.RestartServer.__new__(module.RestartServer)
    server.kind = "rust"
    server.process = Process()
    server.log = io.StringIO()
    log = server.log
    server.events = []
    server.base_url = "http://127.0.0.1:1"
    server.reports = tmp_path
    expected = outcome == "running" or (crash and outcome == "forced-kill")
    if expected:
        server.stop(crash=crash)
    else:
        with pytest.raises(RuntimeError, match="Unexpected server termination"):
            server.stop(crash=crash)
    assert server.process is None
    assert log.closed
    event = server.events[-1]
    assert event["expected_termination"] == expected
    assert event.get("intentional_crash", False) == crash
    assert (tmp_path / "lifecycle.json").is_file()


def test_restart_preserves_endpoint_directory_and_explicit_profile(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "tools"))
    module = importlib.import_module("restart_server")
    server = module.RestartServer.__new__(module.RestartServer)
    server.directory = tmp_path
    server.base_url = "http://127.0.0.1:1"
    server.persistent = True
    events = []
    server.stop = lambda **kwargs: events.append(("stop", kwargs))
    server.start = lambda: events.append(("start", server.persistent))
    server.restart(crash=True, persistent=False)
    assert events == [("stop", {"crash": True}), ("start", False)]
    assert server.directory == tmp_path
    assert server.base_url == "http://127.0.0.1:1"


def test_restart_runner_retains_metadata_when_report_is_rejected(monkeypatch, tmp_path):
    import json
    import sys
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[2] / "tools"))
    runner = importlib.import_module("run_sessions")
    jar = tmp_path / "reference.jar"
    jar.write_bytes(b"fixture")
    monkeypatch.setattr(runner, "ROOT", tmp_path)
    monkeypatch.setattr(sys, "argv", ["run_sessions", "--server", "java", "--jar", str(jar)])
    monkeypatch.setattr(runner, "load_reference", lambda: {"source_commit": "fixture"})
    monkeypatch.setattr(runner, "verify_artifact", lambda *_: None)
    monkeypatch.setattr(runner.subprocess, "check_output", lambda *_args, **_kwargs: "fixture java")
    monkeypatch.setattr(runner.signal, "signal", lambda *_: None)
    monkeypatch.setattr(runner.pytest, "main", lambda *_args, **_kwargs: 0)

    def reject(_path):
        raise RuntimeError("Skipped or missing test report")

    monkeypatch.setattr(runner, "verify_test_report", reject)
    with pytest.raises(RuntimeError, match="Skipped or missing"):
        runner.main()
    metadata = json.loads(next((tmp_path / "reports").glob("*/run.json")).read_text())
    assert metadata["pytest_exit_code"] == 0
    assert metadata["runner_error"] == "RuntimeError"
    assert "test_report" not in metadata
