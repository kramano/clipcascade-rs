"""Failure-sensitive teardown and result checks shared by disposable runners."""
import subprocess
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


def verify_test_report(path):
    """Pytest also exits zero with skipped/xfail cases; require actual passes."""
    cases = list(ET.parse(path).getroot().iter("testcase"))
    counts = {"tests": len(cases)}
    for status in ("failure", "error", "skipped"):
        counts[status] = sum(case.find(status) is not None for case in cases)
    if not cases or any(counts[status] for status in ("failure", "error", "skipped")):
        raise RuntimeError(f"Incomplete or unsuccessful test report: {counts}; see {path}")
    return counts
