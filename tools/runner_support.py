"""Failure-sensitive teardown and result checks shared by disposable runners."""
from importlib.metadata import version
import subprocess
import sys
import xml.etree.ElementTree as ET


def interrupted(signum, _frame):
    # SystemExit unwinds TemporaryDirectory and the server's finally block.
    raise SystemExit(128 + signum)


def stop_server(process, *, expected_exit_codes, timeout=15):
    was_running = process.poll() is None
    forced_kill = False
    if was_running:
        process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        forced_kill = True
        process.kill()
        process.wait(timeout=timeout)
    return {
        "server_stopped": process.poll() is not None,
        "server_exit_code": process.returncode,
        "forced_kill": forced_kill,
        "shutdown_clean": was_running and not forced_kill
        and process.returncode in expected_exit_codes,
    }


def verify_test_report(path, *, expected_tests=None):
    """Pytest also exits zero with skipped/xfail cases; require actual passes."""
    cases = list(ET.parse(path).getroot().iter("testcase"))
    counts = {"tests": len(cases)}
    for status in ("failure", "error", "skipped"):
        counts[status] = sum(case.find(status) is not None for case in cases)
    if not cases or any(counts[status] for status in ("failure", "error", "skipped")):
        raise RuntimeError(f"Incomplete or unsuccessful test report: {counts}; see {path}")
    if expected_tests is not None and len(cases) != expected_tests:
        raise RuntimeError(f"Incomplete test report: expected {expected_tests} cases, got {len(cases)}; see {path}")
    return counts


def contract_selection(suite):
    """Keep the existing baseline explicit when exploring generated properties."""
    if suite == "all":
        return ["tests/contract", "tests/harness"]
    if suite == "baseline":
        return ["tests/contract", "tests/harness", "-m", "not properties and not replay"]
    if suite == "regressions":
        return ["tests/regressions"]
    if suite in ("http", "legacy", "extended", "properties", "replay"):
        return ["tests/contract", "-m", suite]
    raise ValueError(f"Unknown suite: {suite}")


def protocol_case_count(root, suite, replay):
    if suite == "properties":
        return 12
    if suite == "replay":
        return 1 if replay else len(list((root / "tests/corpus").glob("*.json")))
    return None


def protocol_runtime():
    return {"python": sys.version, "hypothesis": version("hypothesis")}


def suite_timeout(suite):
    if suite in ("all", "properties"):
        return 1800
    return 600 if suite == "baseline" else 300
