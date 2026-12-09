"""Generated common P2S contract; every draw and shrink owns fresh resources."""
import hashlib
import json
from pathlib import Path

from hypothesis import given, strategies as st
import pytest

from tests.support.protocol_generators import lifecycle_scenarios, wire_scenarios
from tests.support.protocol_replay import execute
from tests.support.protocol_scenarios import dumps

pytestmark = [pytest.mark.contract, pytest.mark.properties]


def run(scenario, admin, base_url, pytestconfig, name):
    directory = Path(pytestconfig.getoption("--protocol-failures"))
    trace = execute(scenario, admin, base_url, failure_path=directory / f"{name}.json")
    directory.mkdir(parents=True, exist_ok=True)
    with (directory / "completed.jsonl").open("a", encoding="utf-8") as output:
        output.write(json.dumps({"case": name, "scenario_sha256": hashlib.sha256(
            dumps(scenario).encode()).hexdigest(), "observations": trace}, sort_keys=True) + "\n")


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
@pytest.mark.parametrize("kind", ["legacy", "targeted", "ccb1"])
@given(data=st.data())
def test_generated_wire(admin, base_url, pytestconfig, version, kind, data):
    scenario = data.draw(wire_scenarios(version, kind), label="portable scenario")
    run(scenario, admin, base_url, pytestconfig, f"wire-{kind}-{version}")


@pytest.mark.parametrize("version", ["1.0", "1.1", "1.2"])
@given(data=st.data())
def test_generated_lifecycle(admin, base_url, pytestconfig, version, data):
    scenario = data.draw(lifecycle_scenarios(version), label="portable lifecycle")
    run(scenario, admin, base_url, pytestconfig, f"lifecycle-{version}")
