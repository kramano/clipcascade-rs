"""Check the measurement oracle, including the Apple Silicon CPU-unit trap."""
import os
from pathlib import Path
import resource
import sys
import subprocess
import time

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
import benchmark as b


@pytest.mark.parametrize("codec", ["json", "ccb1"])
def test_content_oracle_rejects_corruption_and_wrong_phase(codec):
    payload = b.Payload(codec, "files", 4096, "original")
    body = payload.body(7)
    assert payload.validate(body) == 7
    bad = bytearray(body)
    bad[-3] ^= 1
    with pytest.raises((AssertionError, ValueError, KeyError)):
        payload.validate(bytes(bad))
    with pytest.raises(AssertionError):
        b.Payload(codec, "files", 4096, "different").validate(body)


def test_cpu_counter_matches_independent_getrusage():
    if sys.platform != "darwin":
        pytest.skip("macOS-only resource collector")
    def cpu():
        r = resource.getrusage(resource.RUSAGE_SELF)
        return r.ru_utime + r.ru_stime
    first, before = b.usage(os.getpid()), cpu()
    deadline = time.monotonic() + .15
    while time.monotonic() < deadline:
        pass
    after, last = cpu(), b.usage(os.getpid())
    assert after - before > .02
    assert last["cpu_s"] - first["cpu_s"] == pytest.approx(after - before, abs=.01)
    assert last["rss_bytes"] > 0


def test_quantile_nearest_rank_keeps_outlier():
    assert b.quantile([1] * 98 + [10, 1000], .99) == 10
    assert b.quantile([1] * 98 + [10, 1000], 1) == 1000


def test_startup_clock_has_same_origin_across_processes():
    before = b.now()
    child = float(subprocess.check_output([sys.executable, "-c",
        "import time; print(time.clock_gettime(time.CLOCK_MONOTONIC))"], text=True))
    assert before <= child <= b.now()


def test_duplicate_or_wrong_recipient_fails():
    from tests.support.client import Frame
    for recipient in (1, 0):
        group = object.__new__(b.Group)
        group.stop = b.threading.Event()
        group.payload = b.Payload("json", "text", 256, "test")
        group.expected = {0: (0, 0)}
        group.rows, group.errors, group.seen = [], [], set()
        group.clients = [None] * 4
        class Client:
            def receive(self, timeout):
                return Frame("MESSAGE", {}, group.payload.body(0))
        group.read(recipient, Client())
        assert len(group.rows) == (1 if recipient == 1 else 0)
        assert "Duplicate delivery" in group.errors[0] if recipient == 1 else "Wrong recipient" in group.errors[0]
