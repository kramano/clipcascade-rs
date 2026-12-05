"""Runners must reject incomplete evidence and always tear down disposable servers."""
import importlib
import json
import os
from pathlib import Path
import selectors
import signal
import subprocess
import sys
from types import SimpleNamespace

import pytest


TOOLS = Path(__file__).resolve().parents[2] / "tools"


@pytest.mark.parametrize("runner_name", ["run_reference", "run_rust"])
@pytest.mark.parametrize("outcome", ["passed", "pytest-failed", "skipped", "crashed", "forced-kill"])
@pytest.mark.parametrize("suite", ["http", "legacy", "extended", "all", "regressions"])
def test_runner_result_and_teardown(monkeypatch, tmp_path, runner_name, outcome, suite):
    monkeypatch.syspath_prepend(str(TOOLS))
    runner = importlib.import_module(runner_name)
    support = importlib.import_module("runner_support")
    monkeypatch.setattr(runner, "ROOT", tmp_path)
    arguments = ["--http-only"] if suite == "http" else ["--suite", suite]
    monkeypatch.setattr(sys, "argv", [runner_name, *arguments])
    monkeypatch.setenv("PYTEST_ADDOPTS", "-k test_public_liveness")
    signals = {}
    monkeypatch.setattr(signal, "signal", lambda signum, handler: signals.update({signum: handler}))
    binary = tmp_path / "debug" / "clipcascade-server"
    binary.parent.mkdir()
    binary.write_bytes(b"test binary")
    (tmp_path / "Cargo.lock").write_text("test lockfile")
    jar = tmp_path / "reference.jar"
    jar.write_bytes(b"test jar")
    if runner_name == "run_reference":
        reference = dict(release="test", source_commit="test", url="test", repository="test", note="test")
        monkeypatch.setattr(runner, "load_reference", lambda: reference)
        monkeypatch.setattr(runner, "artifact_path", lambda _: jar)
        monkeypatch.setattr(runner, "verify_artifact", lambda *_: "test checksum")

    class Process:
        returncode = None
        terminated = False
        killed = False

        def poll(self):
            return self.returncode

        def terminate(self):
            self.terminated = True
            if outcome != "forced-kill":
                self.returncode = 143 if runner_name == "run_reference" else 0

        def kill(self):
            self.killed = True
            self.returncode = -signal.SIGKILL

        def wait(self, timeout=None):
            if self.returncode is None:
                raise subprocess.TimeoutExpired("server", timeout)
            return self.returncode

    process = Process()
    launched = {}

    def popen(_command, **kwargs):
        launched.update(kwargs)
        return process

    def check_output(command, **_kwargs):
        if command[:2] == ["cargo", "metadata"]:
            return json.dumps({"target_directory": str(tmp_path)})
        if command[:2] == ["git", "status"]:
            return ""
        return "test version or commit"

    def run(command, **_kwargs):
        if "pytest" not in command:
            return SimpleNamespace(returncode=0)
        assert "PYTEST_ADDOPTS" not in _kwargs["env"], "Inherited filter silently reduces the suite"
        if suite == "all":
            assert command[3:5] == ["tests/contract", "tests/harness"]
        elif suite == "regressions":
            assert command[3] == "tests/regressions"
        else:
            assert command[3:6] == ["tests/contract", "-m", suite]
        report = Path(command[command.index("--junitxml") + 1])
        status = "<skipped/>" if outcome == "skipped" else ""
        report.write_text(f"<testsuites><testsuite><testcase>{status}</testcase></testsuite></testsuites>")
        if outcome == "crashed":
            process.returncode = 9
        return SimpleNamespace(returncode=1 if outcome == "pytest-failed" else 0)

    monkeypatch.setattr(subprocess, "Popen", popen)
    monkeypatch.setattr(subprocess, "check_output", check_output)
    monkeypatch.setattr(subprocess, "run", run)

    class Health:
        def __enter__(self):
            return self

        def __exit__(self, *_):
            pass

        def get(self, *_args, **_kwargs):
            return SimpleNamespace(status_code=200, text="OK")

    class Reservation(Health):
        def bind(self, _address):
            pass

        def getsockname(self):
            return ("127.0.0.1", 12345)

    monkeypatch.setattr(runner.requests, "Session", Health)
    monkeypatch.setattr(runner.socket, "socket", Reservation)
    if outcome == "skipped":
        with pytest.raises(RuntimeError, match="Incomplete or unsuccessful"):
            runner.main()
    else:
        assert runner.main() == (0 if outcome == "passed" else 1)
    assert signals[signal.SIGTERM] is support.interrupted
    assert process.poll() is not None
    assert process.killed == (outcome == "forced-kill")
    assert not Path(launched["cwd"]).exists(), "Temporary database and credential directory survived"
    report = next((tmp_path / "reports").glob("*/*-*.json"))
    metadata = json.loads(report.read_text())
    assert metadata["suite"] == suite
    assert metadata["server_stopped"]
    assert metadata["shutdown_clean"] == (outcome not in ("crashed", "forced-kill"))


@pytest.mark.parametrize("xml", [
    "<testsuites/>",
    "<testsuite><testcase><skipped type='pytest.xfail'/></testcase></testsuite>",
    "<testsuite><testcase><failure/></testcase></testsuite>",
    "<testsuite><testcase><error/></testcase></testsuite>",
])
def test_report_requires_completed_passing_tests(monkeypatch, tmp_path, xml):
    monkeypatch.syspath_prepend(str(TOOLS))
    support = importlib.import_module("runner_support")
    report = tmp_path / "tests.xml"
    report.write_text(xml)
    with pytest.raises(RuntimeError, match="Incomplete or unsuccessful"):
        support.verify_test_report(report)


def test_sigterm_unwinds_runtime_and_reaps_child(tmp_path):
    # Exercise actual signals/processes; readiness comes from a pipe, never sleep.
    script = """
import json, signal, subprocess, sys, tempfile
from runner_support import interrupted, stop_server
signal.signal(signal.SIGTERM, interrupted)
with tempfile.TemporaryDirectory(dir=sys.argv[1]) as runtime:
    child = subprocess.Popen([sys.executable, '-c',
        'import signal; print("ready", flush=True); signal.pause()'], stdout=subprocess.PIPE, text=True)
    try:
        assert child.stdout.readline() == 'ready\\n'
        print(json.dumps({'pid': child.pid, 'runtime': runtime}), flush=True)
        signal.pause()
    finally:
        stop_server(child, expected_exit_codes=(-signal.SIGTERM,))
"""
    env = dict(os.environ, PYTHONPATH=str(TOOLS))
    process = subprocess.Popen([sys.executable, "-c", script, str(tmp_path)], env=env,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        with selectors.DefaultSelector() as ready_event:
            ready_event.register(process.stdout, selectors.EVENT_READ)
            assert ready_event.select(timeout=10), "Signal-test child did not become ready"
        ready = json.loads(process.stdout.readline())
        process.terminate()
        _, errors = process.communicate(timeout=10)
        assert process.returncode == 128 + signal.SIGTERM, errors
        assert not Path(ready["runtime"]).exists()
        with pytest.raises(ProcessLookupError):
            os.kill(ready["pid"], 0)
    finally:
        if process.poll() is None:
            process.kill()
        process.wait(timeout=5)
