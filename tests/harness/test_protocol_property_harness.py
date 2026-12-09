"""Corpus rejection, independent vectors, attempt isolation and failure retention."""
from copy import deepcopy
import json
from pathlib import Path
from types import SimpleNamespace

from hypothesis import given, settings
import pytest

from tests.support import fixtures, protocol_replay as replay
from tests.support.protocol_generators import lifecycle_scenarios, wire_scenarios
from tests.support.protocol_scenarios import advance, body, dumps, load, loads, recipients, validate, wire

CORPUS = Path(__file__).resolve().parents[1] / "corpus" / "p2s-v1-boundaries.json"


@settings(max_examples=40)
@given(scenario=wire_scenarios("1.2", "ccb1"))
def test_generated_corpus_roundtrip(scenario):
    assert loads(dumps(scenario)) == scenario


@settings(max_examples=24)
@given(scenario=lifecycle_scenarios("1.1"))
def test_lifecycle_generator_always_has_valid_transitions(scenario):
    assert loads(dumps(scenario)) == scenario


@pytest.mark.parametrize("mutation", [
    lambda s: s.update(format_version=2),
    lambda s: s.update(profile="p2p"),
    lambda s: s.update(synchronization="sleep"),
    lambda s: s.update(password="secret"),
    lambda s: s.update(users=["owner", "owner"]),
    lambda s: s.update(actions=[]),
    lambda s: s["actions"][0].update(cookie="secret"),
    lambda s: s["actions"][0].update(user="missing"),
    lambda s: s["actions"].insert(0, {"op": "subscribe", "client": "sender"}),
    lambda s: s["actions"][-1].update(chunks=[0]),
    lambda s: s["actions"][-1].update(targets=["not_connected"]),
    lambda s: s["actions"][-1]["messages"][0].update(binary_b64="%%%"),
    lambda s: s["actions"][-1]["messages"][0].update(binary_b64="AB=="),
    lambda s: s["actions"][-1]["messages"][0].update(size=True),
    lambda s: s.update(stomp_version="1.0"),  # corpus uses CRLF
    lambda s: s["actions"].insert(4, deepcopy(s["actions"][3])),
])
def test_malformed_corpus_rejected(mutation):
    scenario = load(CORPUS)
    mutation(scenario)
    with pytest.raises(ValueError):
        loads(json.dumps(scenario))


@pytest.mark.parametrize("text", ['{', '{"a":1,"a":2}', 'null', ' ' * 262145])
def test_invalid_json_rejected(text):
    with pytest.raises(ValueError):
        loads(text)


def test_independent_literal_wire_vectors():
    # Hand-counted 77-byte UTF-8 header, not a decoder round trip.
    m = dict(text="", binary_b64="AP+A", size=3, type="text")
    expected = (b'CCB1\x00\x00\x00M{"type":"text","encrypted":true,'
                b'"metadata":{"contentSizeBytes":3},"extra":""}\x00\xff\x80')
    assert body("ccb1", m) == expected
    a = dict(kind="ccb1", messages=[m], chunks=[1, 2, 3], crlf=False)
    stream = b"".join(wire(a, ["peer"]))
    assert stream == (b'\nSEND\ndestination:/app/clipbinary\ncontent-type:application/octet-stream\n'
                      b'content-length:88\nx-clipcascade-recipients:peer\n\n' + expected + b'\0')
    m = dict(text="🌍\0", binary_b64="", size=0, type="text")
    assert body("legacy", m) == (b'{"payload":"\xf0\x9f\x8c\x8d\\u0000","type":"text",'
                                 b'"metadata":{"contentSizeBytes":0}}')


def test_recipient_oracle_independent_table():
    s = load(CORPUS)
    logins, clients = {}, {}
    for a in s["actions"][:11]:
        advance(logins, clients, a)
    requested = ["sender", "receiver", "receiver", "legacy", "foreign", "unknown"]
    assert recipients(clients, "sender", "legacy", [], 4) == {"sender", "receiver", "legacy"}
    assert recipients(clients, "sender", "targeted", requested, 5) == {"sender", "legacy"}
    assert recipients(clients, "sender", "ccb1", requested, 4) == {"receiver"}
    assert recipients(clients, "sender", "ccb1", requested, 5) == set()
    clients["receiver"]["subscribed"] = False
    assert recipients(clients, "sender", "ccb1", requested, 0) == set()
    clients["sender"]["echo"] = False
    assert recipients(clients, "sender", "targeted", ["sender"], 0) == set()


@pytest.mark.parametrize("fail_at", ["login", "action", "success"])
def test_attempt_identities_and_cleanup(monkeypatch, tmp_path, fail_at):
    created, deleted, closed, credentials, sockets = [], [], [], [], []

    class Admin:
        def request(self, method, path, **kwargs):
            if method == "POST":
                created.append(kwargs["json"]["username"])
            else:
                deleted.append(kwargs["json"]["username"])
            return SimpleNamespace(status_code=200, text="ok")

    class Http:
        def __init__(self, url):
            self.url = url

        def login(self, username, password):
            credentials.append((username, password))
            if fail_at == "login":
                raise RuntimeError("synthetic login failure")
            return self

        def close(self):
            closed.append(self)

    def action(self, a, step):
        if a["op"] == "login":
            account = self.users[a["user"]]
            self.accounts.login(account.username, account.password)
        self.stack.callback(sockets.append, step)
        if fail_at == "action":
            raise RuntimeError("synthetic action failure")

    monkeypatch.setattr(fixtures, "HttpClient", Http)
    monkeypatch.setattr(replay.Replay, "action", action)
    scenario = load(CORPUS)
    for _ in range(2):
        path = tmp_path / "last.json"
        if fail_at == "success":
            replay.execute(scenario, Admin(), "http://disposable", failure_path=path)
        else:
            with pytest.raises(RuntimeError):
                replay.execute(scenario, Admin(), "http://disposable", failure_path=path)
            assert load(path) == scenario
            saved = path.read_text() + path.with_suffix(".trace.json").read_text()
            assert all(username not in saved and password not in saved for username, password in credentials)
    assert set(deleted) == set(created) and len(deleted) == len(created)
    assert len(set(created)) == len(created), "Every retry must provision new identities"
    assert len(closed) == len(credentials)
    if fail_at != "login":
        assert sockets, "Socket cleanup did not run"
    if fail_at == "success":
        # Same symbolic user maps to its fresh account for every login in an attempt.
        assert credentials[0] == credentials[2] == credentials[3]
        assert credentials[0] != credentials[5]


def test_cleanup_continues_after_delete_failure(monkeypatch):
    removed, closed = [], []

    class Http:
        def __init__(self, _):
            pass

        def login(self, *_):
            return self

        def close(self):
            closed.append(True)

    class Admin:
        def request(self, method, _, **kwargs):
            if method == "DELETE":
                removed.append(kwargs["json"]["username"])
                raise RuntimeError("delete failed")
            return SimpleNamespace(status_code=200)

    monkeypatch.setattr(fixtures, "HttpClient", Http)
    with pytest.raises(AssertionError, match="cleanup failed"):
        with fixtures.account_scope(Admin(), "http://disposable") as accounts:
            accounts.create()
            accounts.create()
    assert len(removed) == len(closed) == 2


@pytest.mark.parametrize("suite", ["properties", "replay"])
@pytest.mark.parametrize("runner_name", ["run_reference", "run_rust"])
@pytest.mark.parametrize("outcome", ["passed", "pytest-failed", "skipped", "crashed", "forced-kill"])
def test_property_runner_selection_and_teardown(monkeypatch, tmp_path, runner_name, outcome, suite):
    import importlib
    from tests.harness.test_contract_runners import test_runner_result_and_teardown, TOOLS
    monkeypatch.syspath_prepend(str(TOOLS))
    runner = importlib.import_module(runner_name)
    support = importlib.import_module("runner_support")
    corpus = tmp_path / "tests" / "corpus"
    corpus.mkdir(parents=True)
    (corpus / "one.json").write_text("{}")

    def verify(path, *, expected_tests):
        assert expected_tests == (12 if suite == "properties" else 1)
        # The shared process mock writes one outcome sentinel, not a real suite.
        return support.verify_test_report(path)

    monkeypatch.setattr(runner, "verify_test_report", verify)
    test_runner_result_and_teardown(monkeypatch, tmp_path, runner_name, outcome, suite)


@pytest.mark.parametrize("count", [1, 11, 13])
def test_property_report_rejects_partial_or_extra_cases(monkeypatch, tmp_path, count):
    import importlib
    from tests.harness.test_contract_runners import TOOLS
    monkeypatch.syspath_prepend(str(TOOLS))
    support = importlib.import_module("runner_support")
    path = tmp_path / "tests.xml"
    path.write_text("<testsuite>" + "<testcase/>" * count + "</testsuite>")
    with pytest.raises(RuntimeError, match="Incomplete"):
        support.verify_test_report(path, expected_tests=12)


def test_replay_collection_rejects_empty_or_malformed_corpus(tmp_path):
    class Config:
        def getoption(self, _):
            return [tmp_path / "missing.json"]
    metafunc = SimpleNamespace(fixturenames=["protocol_scenario_path"], config=Config())
    with pytest.raises(FileNotFoundError):
        fixtures.pytest_generate_tests(metafunc)
    (tmp_path / "missing.json").write_text("{}")
    with pytest.raises(ValueError):
        fixtures.pytest_generate_tests(metafunc)


def test_hypothesis_final_shrink_is_portable_and_each_attempt_cleans(monkeypatch, tmp_path):
    from contextlib import contextmanager
    from hypothesis import seed, strategies as st
    opened, cleaned = [], []

    @contextmanager
    def scope(*_):
        attempt = len(opened)
        opened.append(attempt)
        try:
            yield SimpleNamespace(create=lambda: SimpleNamespace(username=f"ephemeral-{attempt}", password="private"))
        finally:
            cleaned.append(attempt)

    def action(self, a, step):
        if a["op"] == "publish":
            assert int(a["messages"][0]["text"]) < 3, "deliberate model failure"

    monkeypatch.setattr(replay, "account_scope", scope)
    monkeypatch.setattr(replay.Replay, "action", action)
    path = tmp_path / "minimized.json"

    @seed(42)
    @settings(max_examples=30, deadline=None, database=None)
    @given(n=st.integers(min_value=0, max_value=50))
    def failing(n):
        scenario = load(CORPUS)
        for a in scenario["actions"]:
            if a["op"] == "publish":
                a["messages"][0]["text"] = str(n)
        replay.execute(scenario, None, "http://disposable", failure_path=path)

    with pytest.raises(AssertionError, match="deliberate model failure"):
        failing()
    assert load(path)["actions"][-1]["messages"][0]["text"] == "3"
    assert opened == cleaned and len(opened) > 2
    assert "ephemeral-" not in path.read_text() and "private" not in path.read_text()


def test_replay_substitutes_symbolic_targets_without_recording_peer_ids(monkeypatch):
    from contextlib import ExitStack
    from tests.support.client import Frame
    scenario = load(CORPUS)
    action = scenario["actions"][-1]
    streams = []
    traces = []
    for generation in (1, 2):
        with ExitStack() as stack:
            runtime = replay.Replay(None, stack, "1.2")
            for a in scenario["actions"][:11]:
                advance(runtime.logins, runtime.clients, a)
            runtime.ids = {name: f"ephemeral-{generation}-{index}"
                           for index, name in enumerate(runtime.clients)}
            chunks = []
            for name in runtime.clients:
                runtime.sockets[name] = SimpleNamespace(
                    ws=SimpleNamespace(send_binary=chunks.append),
                    message=lambda: Frame("MESSAGE", {"content-type": "application/octet-stream"},
                                          body("ccb1", action["messages"][0])),
                    assert_quiet=lambda **_: None)
            monkeypatch.setattr(runtime, "barrier", lambda *_: None)
            runtime.action(action, 11)
            stream = b"".join(chunks)
            expected_header = ("x-clipcascade-recipients:" + ",".join(
                "unknown-property-peer" if name == "unknown" else runtime.ids[name]
                for name in action["targets"])).encode()
            assert expected_header in stream
            assert b"sender,receiver" not in stream
            streams.append(stream)
            traces.append(runtime.trace)
    assert streams[0] != streams[1]
    assert traces[0] == traces[1]
    assert "ephemeral-" not in json.dumps(traces)


def test_baseline_selection_keeps_old_contract_and_harness(monkeypatch):
    import importlib
    from tests.harness.test_contract_runners import TOOLS
    monkeypatch.syspath_prepend(str(TOOLS))
    support = importlib.import_module("runner_support")
    assert support.contract_selection("baseline") == [
        "tests/contract", "tests/harness", "-m", "not properties and not replay"]
    assert support.contract_selection("all") == ["tests/contract", "tests/harness"]
    with pytest.raises(ValueError, match="Unknown suite"):
        support.contract_selection("typo")


@pytest.mark.parametrize("path", sorted((CORPUS.parent / "regressions").glob("*.json")), ids=lambda p: p.stem)
def test_regression_corpus_is_portable(path):
    scenario = load(path)
    assert loads(dumps(scenario)) == scenario


def test_manual_regression_really_splits_header_crlf():
    scenario = load(CORPUS.parent / "regressions/p2s-v1-crlf-split.json")
    action = scenario["actions"][-1]
    chunks = wire(action, [])
    assert len(chunks) == 2
    assert chunks[0].endswith(b"\r\n\r") and chunks[1].startswith(b"\n{")
    assert b"".join(chunks) == b"".join(wire({**action, "chunks": []}, []))
