#!/usr/bin/env python3
"""Prove extended-policy sensitivity with wrong-behavior runtime witnesses.

Each isolated mutant must compile, exhibit the named policy failure, and be
rejected by that exact Verus obligation. Production sources are never changed.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile

from check_state_mutations import ROOT, RUNNER, run, specific_proof_failure, replace_once

PRELUDE = '''use clipcascade_rs::state::*;
fn key(id: usize, generation: u64) -> ConnectionKey {
    ConnectionKey { id: ConnectionId(id), generation: Generation(generation) }
}
fn setup(sender_binary: bool, target_binary: bool, target_updates: bool, limit: Option<u64>) -> Core {
    let mut core = Core::new();
    let login = core.register_login(UserId(7), AuthEventId(1)).id.unwrap();
    core.connect_with_capabilities(login, key(0, 0), false, None,
        Capabilities { binary: sender_binary, recipient_updates: false });
    core.connect_with_capabilities(login, key(1, 0), false, limit,
        Capabilities { binary: target_binary, recipient_updates: target_updates });
    core.subscribe(key(0, 0), SubscriptionId(1));
    core.subscribe(key(1, 0), SubscriptionId(1));
    core
}
#[test]
fn mutation_demonstrates_wrong_extended_policy() {
'''


def in_body(source, function, old, new):
    match = re.search(rf"^( *)(?:pub )?fn {re.escape(function)}\(", source, re.MULTILINE)
    if not match:
        raise ValueError(f"Function not found: {function}")
    indent = match.group(1)
    start = source.index(f"\n{indent}{{", match.end()) + len(indent) + 2
    end = source.index(f"\n{indent}}}", start)
    return source[:start] + replace_once(source[start:end], old, new) + source[end:]


MUTATIONS = [
    {
        "name": "sender-capability", "file": "routing.rs", "function": "is_eligible",
        "old": "DeliveryKind::TargetedJson => p.sender_binary && (!same || !p.no_self_echo)",
        "new": "DeliveryKind::TargetedJson => !same || !p.no_self_echo",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let core = setup(false, true, false, None);
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), None, &[key(1, 0)], DeliveryKind::TargetedJson).len(), 1);
''',
    },
    {
        "name": "binary-receiver-capability", "file": "routing.rs", "function": "is_eligible",
        "old": "DeliveryKind::Ccb1 => p.sender_binary && c.recipient.binary && !same",
        "new": "DeliveryKind::Ccb1 => p.sender_binary && !same",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let core = setup(true, false, false, None);
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "binary-self-echo", "file": "routing.rs", "function": "is_eligible",
        "old": "DeliveryKind::Ccb1 => p.sender_binary && c.recipient.binary && !same",
        "new": "DeliveryKind::Ccb1 => p.sender_binary && c.recipient.binary",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let core = setup(true, true, false, None);
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(0, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "target-generation", "file": "routing.rs", "function": "target_requested",
        "old": "&& targets[i].generation.0 == key.generation.0", "new": "",
        "kind": "postcondition not satisfied", "obligation": "found == requested(targets@, key)",
        "witness": '''    let core = setup(true, true, false, None);
    // The indexed Core now rejects a stale generation before this helper too.
    // Exercise the helper's own exact-membership contract directly.
    assert!(clipcascade_rs::routing::target_requested(&[key(1, 99)], key(1, 0)));
    assert!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 99)], DeliveryKind::Ccb1).is_empty());
''',
    },
    {
        "name": "extended-receive-limit", "file": "routing.rs", "function": "is_eligible",
        "old": "(Some(size), Some(limit)) => size <= limit", "new": "(Some(_size), Some(_limit)) => true",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let core = setup(true, true, false, Some(0));
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "extended-completeness", "file": "routing.rs", "function": "select_targeted_recipients",
        "old": "result.push(c.recipient);", "new": "// deliberately lose every selected target",
        "kind": "assertion failed", "obligation": "implies result@.contains(connections@[j].recipient)",
        "witness": '''    let core = setup(true, true, false, None);
    assert!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).is_empty());
''',
    },
    {
        "name": "control-update-opt-in", "file": "routing.rs", "function": "select_discovery",
        "old": "&& (!updates_only || c.updates)", "new": "",
        "kind": "assertion failed", "obligation": "assert(visible(user, *c, updates_only));",
        "witness": '''    let core = setup(true, true, false, None);
    assert_eq!(core.recipient_updates(UserId(7)).len(), 2);
''',
    },
    {
        "name": "discovery-readiness", "file": "routing.rs", "function": "select_discovery",
        "old": "&& c.ready", "new": "",
        "kind": "assertion failed", "obligation": "assert(visible(user, *c, updates_only));",
        "witness": '''    let mut core = setup(true, true, true, None);
    core.unsubscribe(key(1, 0), SubscriptionId(1));
    assert_eq!(core.discover(UserId(7)).len(), 2);
''',
    },
    {
        "name": "queued-update-readiness", "file": "state.rs", "function": "recipient_update_is_current",
        "old": "&& self.has_subscription(recipient.key)", "new": "",
        "kind": "postcondition not satisfied", "obligation": "result == self.update_current(*recipient)",
        "witness": '''    let mut core = setup(true, true, true, None);
    let recipient = core.recipient_updates(UserId(7))[0];
    core.unsubscribe(key(1, 0), SubscriptionId(1));
    assert!(core.recipient_update_is_current(&recipient));
''',
    },
    {
        "name": "binary-required-size", "file": "routing.rs", "function": "is_eligible",
        "old": "&& p.content_size.is_some()", "new": "",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let core = setup(true, true, false, Some(0));
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), None, &[key(1, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "extended-user-isolation", "file": "routing.rs", "function": "is_eligible",
        "old": "&& c.user.0 == p.user.0", "new": "",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let mut core = setup(true, true, false, None);
    let foreign = core.register_login(UserId(99), AuthEventId(2)).id.unwrap();
    core.connect_with_capabilities(foreign, key(2, 0), false, None, Capabilities { binary: true, recipient_updates: false });
    core.subscribe(key(2, 0), SubscriptionId(1));
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(2, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "extended-target-readiness", "file": "routing.rs", "function": "is_eligible",
        "old": "&& c.ready", "new": "",
        "kind": "postcondition not satisfied", "obligation": "allowed == eligible(*p, *c)",
        "witness": '''    let mut core = setup(true, true, false, None);
    core.unsubscribe(key(1, 0), SubscriptionId(1));
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).len(), 1);
''',
    },
    {
        "name": "duplicate-target-effect", "file": "routing.rs", "function": "select_targeted_recipients",
        "old": "result.push(c.recipient);", "new": "result.push(c.recipient); result.push(c.recipient);",
        "kind": "invariant not satisfied at end of loop body", "obligation": "unique_keys(connections@) ==> result@.no_duplicates()",
        "witness": '''    let core = setup(true, true, false, None);
    assert_eq!(core.publish_targeted(key(0, 0), MessageId(1), Some(1), &[key(1, 0)], DeliveryKind::Ccb1).len(), 2);
''',
    },
]


def main():
    report = Path(tempfile.mkdtemp(prefix="extended-mutations-", dir=ROOT / "reports"))
    print(f"Reports: {report}", flush=True)
    pins = json.loads((ROOT / "tools/verus-toolchain.json").read_text())
    env = os.environ.copy()
    env["RUSTUP_TOOLCHAIN"] = pins["rust"]
    env["CARGO_TARGET_DIR"] = str(ROOT / "target/extended-mutations")
    # The library and all production sources are copied, but only proof sources
    # are the subject of this mutation check; async adapters are outside its proof target.
    originals = {name: (ROOT / "server/src" / name).read_text()
                 for name in ("lib.rs", "state.rs", "recipients.rs", "routing.rs")}
    summary = {"pins": pins, "source_sha256": {name: hashlib.sha256(text.encode()).hexdigest()
               for name, text in originals.items()}, "mutations": []}
    baseline, summary["baseline"] = run([sys.executable, str(RUNNER)], report / "baseline.log", env)
    if baseline.returncode != 0 or not re.search(r"verification results:: \d+ verified, 0 errors", baseline.stdout):
        raise SystemExit(f"Unmodified proof did not pass: {report}")
    for mutation in MUTATIONS:
        name = mutation["name"]
        mutated = in_body(originals[mutation["file"]], mutation["function"], mutation["old"], mutation["new"])
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-extended-{name}-") as location:
            checkout = Path(location)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            shutil.copytree(ROOT / "server", checkout / "server", ignore=shutil.ignore_patterns("target", "__pycache__"))
            (checkout / "server/src" / mutation["file"]).write_text(mutated)
            (checkout / "server/tests/extended_mutation_witness.rs").write_text(PRELUDE + mutation["witness"] + "}\n")
            runtime, runtime_info = run(["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"), "--locked", "--offline",
                "-p", "clipcascade-rs", "--test", "extended_mutation_witness"], report / f"{name}-runtime.log", env)
            if runtime.returncode != 0:
                print(runtime.stdout, file=sys.stderr, flush=True)
                raise SystemExit(f"Mutant did not compile/show intended behavior: {name}; {report}")
            proof, proof_info = run([sys.executable, str(RUNNER), "--source", str(checkout / "server/src/lib.rs")], report / f"{name}-proof.log", env)
            if proof.returncode == 0 or not specific_proof_failure(proof.stdout, mutation["kind"], mutation["obligation"]):
                raise SystemExit(f"Named proof obligation did not fail cleanly: {name}; {report}")
            summary["mutations"].append({**mutation, "runtime": runtime_info, "proof": proof_info})
            (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(f"{name}: runtime witness passed; intended proof obligation rejected", flush=True)
    for name, original in originals.items():
        if (ROOT / "server/src" / name).read_text() != original:
            raise SystemExit(f"Production proof source changed during run: {name}")
    print(f"{len(MUTATIONS)}/{len(MUTATIONS)} extended mutations rejected; production proof sources unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
