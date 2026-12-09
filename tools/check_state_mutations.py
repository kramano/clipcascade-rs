#!/usr/bin/env python3
"""Reject state-policy mutants in disposable copies, with executable witnesses.

The original full library must verify first. Each mutation must compile and show
its specific wrong runtime behavior, then fail the named Verus obligation. Parse,
compiler and unsupported-code errors, timeouts, and unrelated proof failures do
not count. Source snapshots and complete diagnostics are recorded in reports/.
"""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
RUNNER = ROOT / "tools/verify_verus.py"
SOURCE = ROOT / "server/src/state.rs"

PRELUDE = '''use clipcascade_rs::state::*;
fn key(id: usize, generation: u64) -> ConnectionKey {
    ConnectionKey { id: ConnectionId(id), generation: Generation(generation) }
}
fn login(core: &mut Core, user: u64, event: u64) -> LoginId {
    core.register_login(UserId(user), AuthEventId(event)).id.unwrap()
}
#[test]
fn mutation_really_changes_state_policy() {
    let mut core = Core::new();
'''


def replace_once(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f"Expected exactly one mutation anchor: {old!r}")
    return source.replace(old, new)


def in_function(source, name, old, new):
    """Restrict runtime replacements to one function, leaving specs untouched."""
    match = re.search(rf"^    (?:pub )?fn {re.escape(name)}\(", source, re.MULTILINE)
    if not match:
        raise ValueError(f"Function not found: {name}")
    start = source.index("\n    {", match.end()) + len("\n    {")
    end = source.index("\n    }", start)
    return source[:start] + replace_once(source[start:end], old, new) + source[end:]


# Anchors identify policy expressions, not line numbers. Changing a production
# anchor requires revisiting the witness and obligation rather than silently
# accepting a different mutant.
MUTATIONS = [
    {
        "name": "revoked-connect",
        "function": "connect_with_capabilities",
        "old": "if !self.logins[login.0].valid { return Transition { status: Status::Revoked, effects }; }",
        "new": "// deliberately permit a revoked login to connect",
        "obligation": "assert(self.live(key));",
        "kind": "assertion failed",
        "witness": '''    let id = login(&mut core, 7, 1);
    core.revoke_login(id);
    assert!(!core.logins()[id.0].valid);
    assert_eq!(core.connect(id, key(0, 0), false, None).status, Status::Applied);
    assert!(core.connections()[0].open);
''',
    },
    {
        "name": "stale-generation",
        "function": "key_status",
        "old": "if c.generation.0 != key.generation.0 { return Status::Stale; }",
        "new": "// deliberately accept callbacks from an obsolete generation",
        "obligation": "(status == Status::Applied) == self.live(key)",
        "kind": "postcondition not satisfied",
        "witness": '''    let id = login(&mut core, 7, 1);
    core.connect(id, key(0, 0), false, None);
    core.connect(id, key(0, 1), false, None);
    assert_eq!(core.disconnect(key(0, 0)).status, Status::Applied);
    assert_eq!(core.connections()[0].generation, Generation(1));
    assert!(!core.connections()[0].open);
''',
    },
    {
        "name": "revocation-does-not-invalidate",
        "function": "revoke_login",
        "old": "Login { valid: false, ..entry }",
        "new": "Login { valid: true, ..entry }",
        "obligation": "assert(!self.logins@[login.0 as int].valid);",
        "kind": "assertion failed",
        "witness": '''    let id = login(&mut core, 7, 1);
    core.connect(id, key(0, 0), false, None);
    assert_eq!(core.revoke_login(id).status, Status::Applied);
    assert!(core.logins()[id.0].valid);
    assert_eq!(core.connect(id, key(0, 1), false, None).status, Status::Applied);
''',
    },
    {
        "name": "snapshot-corrupts-owner",
        "function": "snapshot",
        "old": "user_id: c.user.0,",
        "new": "user_id: 99,",
        "obligation": "assert(result@[i as int] == self.snapshot_at(id as int));",
        "kind": "assertion failed",
        "witness": '''    let origin = login(&mut core, 7, 1);
    core.connect(origin, key(0, 0), false, None);
    core.connect(origin, key(1, 0), false, None);
    core.subscribe(key(1, 0), SubscriptionId(1));
    let effects = core.publish(key(0, 0), MessageId(10), None);
    assert!(effects.is_empty());
''',
    },
    {
        "name": "freshness-ignores-sender-revocation",
        "function": "delivery_is_current",
        "old": "self.key_status(delivery.sender) != Status::Applied",
        "new": "delivery.sender.id.0 >= self.connections.len()",
        "obligation": "result == self.deliverable(*delivery)",
        "kind": "postcondition not satisfied",
        "witness": '''    let origin = login(&mut core, 7, 1);
    let target = login(&mut core, 7, 2);
    core.connect(origin, key(0, 0), false, None);
    core.connect(target, key(1, 0), false, None);
    core.subscribe(key(1, 0), SubscriptionId(1));
    let effects = core.publish(key(0, 0), MessageId(10), None);
    let Effect::Deliver(delivery) = effects[0] else { panic!("expected delivery") };
    core.revoke_login(origin);
    assert!(!core.logins()[origin.0].valid);
    assert!(core.delivery_is_current(&delivery));
''',
    },
    {
        "name": "cached-readiness-forges-subscription",
        "function": "has_subscription",
        "old": "self.subscribed[key.id.0]",
        "new": "true",
        "kind": "postcondition not satisfied", "obligation": "result == self.ready(key)",
        "witness": """    let id = login(&mut core, 7, 1);
    core.connect(id, key(0, 0), false, None);
    assert_eq!(core.publish(key(0, 0), MessageId(1), None).len(), 1);
""",
    },
    {
        "name": "target-index-loses-recipient",
        "function": "targeted_ids",
        "old": "if key.id.0 < self.connections.len()",
        "new": "if false && key.id.0 < self.connections.len()",
        "kind": "invariant not satisfied at end of loop body", "obligation": "ids@.contains(targets@[j].id.0)",
        "witness": """    let id = login(&mut core, 7, 1);
    for i in 0..2 {
        core.connect_with_capabilities(id, key(i, 0), false, None, Capabilities { binary: true, recipient_updates: true });
        core.subscribe(key(i, 0), SubscriptionId(1));
    }
    assert!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).is_empty());
""",
    },
    {
        "name": "user-index-loses-live-connection",
        "function": "index_connection",
        "old": "if open { ids.push(id); }",
        "new": "if false && open { ids.push(id); }",
        "kind": "assertion failed", "obligation": "ids@.contains(k) == (if k == id { open }",
        "witness": """    let id = login(&mut core, 7, 1);
    core.connect(id, key(0, 0), false, None);
    core.subscribe(key(0, 0), SubscriptionId(1));
    assert!(core.publish(key(0, 0), MessageId(1), None).is_empty());
""",
    },

]


def run(command, log, env):
    started = time.monotonic()
    try:
        result = subprocess.run(command, cwd=ROOT, env=env, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                timeout=180)
    except subprocess.TimeoutExpired as error:
        log.write_text(str(error))
        raise SystemExit(f"Timeout is not a proof result: {log}") from error
    log.write_text(result.stdout)
    return result, {"command": command, "exit_status": result.returncode,
                    "seconds": round(time.monotonic() - started, 3), "log": log.name}


def specific_proof_failure(output, kind, obligation):
    """Only proof diagnostics are accepted; require the targeted source clause."""
    errors = re.findall(r"^error(?:\[[^]]+\])?: (.+)$", output, re.MULTILINE)
    allowed = ("assertion failed", "postcondition not satisfied",
               "precondition not satisfied", "invariant not satisfied")
    if any(not error.startswith(allowed + ("aborting due to",)) for error in errors):
        return False
    blocks = re.split(r"(?=^error(?:\[[^]]+\])?: )", output, flags=re.MULTILINE)
    intended = any(block.startswith(f"error: {kind}\n") and obligation in block
                   for block in blocks)
    return intended and bool(re.search(r"verification results:: \d+ verified, [1-9]\d* errors", output))


def main():
    reports = ROOT / "reports"
    reports.mkdir(exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix="state-mutations-", dir=reports))
    print(f"Reports: {report}", flush=True)
    pins = json.loads((ROOT / "tools/verus-toolchain.json").read_text())
    env = os.environ.copy()
    env["RUSTUP_TOOLCHAIN"] = pins["rust"]
    env["CARGO_TARGET_DIR"] = str(ROOT / "target/state-mutations")
    original = SOURCE.read_text()
    source_hashes = {str(path.relative_to(ROOT)): hashlib.sha256(path.read_bytes()).hexdigest()
                     for path in sorted((ROOT / "server/src").rglob("*.rs"))}
    summary = {"pins": pins, "source_sha256": source_hashes, "mutations": []}
    baseline, summary["baseline"] = run(
        [sys.executable, str(RUNNER)], report / "baseline.log", env)
    if baseline.returncode != 0 or not re.search(r"verification results:: \d+ verified, 0 errors", baseline.stdout):
        raise SystemExit(f"Unmodified library did not verify: {report / 'baseline.log'}")

    for mutation in MUTATIONS:
        name = mutation["name"]
        try:
            mutant = in_function(original, mutation["function"], mutation["old"], mutation["new"])
        except ValueError as error:
            raise SystemExit(f"Mutation anchor changed ({name}): {error}") from error
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-state-{name}-") as location:
            checkout = Path(location)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            # Build the real package with all compile-time resources, including
            # migrations/assets used by its HTTP binary; do not substitute a core.
            shutil.copytree(ROOT / "server", checkout / "server",
                            ignore=shutil.ignore_patterns("target", "__pycache__"))
            (checkout / "server/src/state.rs").write_text(mutant)
            (checkout / "server/tests").mkdir(exist_ok=True)
            (checkout / "server/tests/state_mutation_witness.rs").write_text(
                PRELUDE + mutation["witness"] + "}\n")
            runtime, runtime_info = run(
                ["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"),
                 "--locked", "--offline", "-p", "clipcascade-rs", "--test", "state_mutation_witness"],
                report / f"{name}-runtime.log", env)
            if runtime.returncode != 0:
                print(runtime.stdout, file=sys.stderr, flush=True)
                raise SystemExit(f"Mutant did not compile/show wrong runtime behavior: {name}; {report}")
            proof, proof_info = run(
                [sys.executable, str(RUNNER), "--source", str(checkout / "server/src/lib.rs")],
                report / f"{name}-proof.log", env)
            if proof.returncode == 0 or not specific_proof_failure(
                    proof.stdout, mutation["kind"], mutation["obligation"]):
                raise SystemExit(f"Named proof obligation did not fail cleanly: {name}; {report}")
            summary["mutations"].append({**mutation, "runtime": runtime_info, "proof": proof_info})
            (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(f"{name}: runtime witness passed; intended proof obligation rejected", flush=True)

    for file, digest in source_hashes.items():
        if hashlib.sha256((ROOT / file).read_bytes()).hexdigest() != digest:
            raise SystemExit(f"Production source changed during mutation run: {file}")
    (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(f"{len(MUTATIONS)}/{len(MUTATIONS)} negative state mutations detected; production sources unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
