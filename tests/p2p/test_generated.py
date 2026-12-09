"""Bounded generated actions; portable file contains no cookies or runtime UUIDs."""
from pathlib import Path
from hypothesis import HealthCheck, given, settings, strategies as st

from tests.support.p2p_scenarios import execute, load

ACTIONS = st.lists(st.tuples(st.sampled_from(["connect", "disconnect", "route", "unknown", "stale"]),
                            st.integers(0, 3), st.integers(0, 3)), min_size=1, max_size=10)


@settings(max_examples=6, deadline=None, derandomize=True, database=None,
          suppress_health_check=[HealthCheck.function_scoped_fixture])
@given(actions=ACTIONS)
def test_symbolic_lifecycle(admin, base_url, artifact_dir, actions):
    # Always exercise an established same-user pair and a foreign peer first.
    scenario = {"version": 1, "actions": [["connect", 0, 0], ["connect", 1, 0], ["connect", 2, 0],
                 ["route", 0, 1], ["route", 0, 2], *[list(action) for action in actions]]}
    execute(scenario, admin, base_url, artifact_dir)


def test_portable_replay(admin, base_url, artifact_dir, request):
    path = request.config.getoption("--p2p-replay")
    scenario = load(path or Path(__file__).with_name("fixtures") / "lifecycle.json")
    execute(scenario, admin, base_url, artifact_dir)
