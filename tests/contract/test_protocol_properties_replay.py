"""Corpus replay uses exactly the generated-test executor and assertions."""
import pytest
from tests.support.protocol_replay import execute
from tests.support.protocol_scenarios import load

pytestmark = [pytest.mark.contract, pytest.mark.replay]


def test_protocol_replay(admin, base_url, protocol_scenario_path):
    execute(load(protocol_scenario_path), admin, base_url)
