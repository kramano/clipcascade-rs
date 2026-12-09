#!/usr/bin/env python3
"""Compile lockout-policy counterexamples and reject their named proof obligations.

The unmodified whole library must verify first. No syntax/type errors, unrelated
proof failures or timeouts count as detection. Production files are never edited.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile

from check_extended_mutations import in_body
from check_state_mutations import ROOT, RUNNER, run, specific_proof_failure

PRELUDE = '''use clipcascade_rs::lockout::*;
fn config() -> Config {
    Config { max_users: 2, max_ips: 3, unique_ips: 2, attempts: 2,
        base_seconds: 10, scale: 2, retention_seconds: 1 }
}
fn allowed(s: &mut Core, c: Config, now: u64, user: u64, ip: u128) -> Ticket {
    match s.attempt(c, now, user, ip) { Decision::Allow(t) => t, d => panic!("{d:?}") }
}
#[test]
fn demonstrates_wrong_lockout_policy() {
    let mut s = Core::new();
    let c = config();
'''
MUTATIONS = [
    dict(name="inclusive-deadline", function="is_locked", old="now <= end", new="now < end",
         obligation="yes == locked(deadline, now)", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    allowed(&mut s, c, 21, 1, 1);
'''),
    dict(name="ip-threshold", function="record", old="if attempts >= c.attempts", new="if attempts > c.attempts",
         obligation="out.attempts == if ip.attempts as int + 1 >= c.attempts", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    assert_eq!(s.ips()[0].attempts, 2);
    assert_eq!(s.ips()[0].deadline, None);
'''),
    dict(name="unique-ip-limit", function="unique_overflow", old="count >= limit", new="count > limit",
         obligation="deny == (!seen && count >= limit)", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 2);
    allowed(&mut s, c, 1, 1, 3);
'''),
    dict(name="duration-scaling", function="record",
         old="multiply(multiply(c.base_seconds, c.scale), locks)", new="multiply(c.base_seconds, locks)",
         obligation="out.deadline == if ip.attempts as int + 1 >= c.attempts", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    assert_eq!(s.ips()[0].deadline, Some(11));
'''),
    dict(name="stale-success", function="success", old="if u.ticket != Some(ticket)", new="if false && u.ticket != Some(ticket)",
         obligation="ok == (c.valid() && old(self).current(ticket))", witness='''
    let old = allowed(&mut s, c, 1, 1, 1);
    allowed(&mut s, c, 1, 1, 1);
    assert!(s.success(c, 1, old));
    assert!(!s.ips().iter().any(|p| p.live));
'''),
    dict(name="foreign-ip-reset", function="change_ips", old="if p.live && p.user == user {", new="if p.live {",
         kind="invariant not satisfied at end of loop body",
         obligation="0 <= j < i ==> self.ips@[j] ==", witness='''
    allowed(&mut s, c, 1, 1, 1);
    allowed(&mut s, c, 1, 2, 1);
    let t = allowed(&mut s, c, 1, 1, 1);
    assert!(s.success(c, 1, t));
    assert!(!s.ips().iter().any(|p| p.live && p.user == 2));
'''),
    dict(name="unlock-keeps-deadline", function="unlock_ip", old="Ip { deadline: None, ..ip }", new="ip",
         obligation="out == (Ip { deadline: None, ..ip })", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    s.unlock(c, 1, 1);
    assert_eq!(s.attempt(c, 1, 1, 1), Decision::Deny(Denial::IpLocked));
'''),
    dict(name="cleanup-active-lock", function="cleanup", old=" || self.any_ip_locked(user, now)", new="",
         obligation="removed == old(self).removable(c, now, user)", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    assert!(s.cleanup(c, 3, 1));
    allowed(&mut s, c, 3, 1, 1);
'''),
    dict(name="ip-capacity", function="put_ip", old="if self.ips.len() >= cap", new="if self.ips.len() == usize::MAX",
         obligation="old(self).ips.len() <= cap ==> final(self).ips.len() <= cap", witness='''
    let c = Config { max_ips: 1, ..c };
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 2);
    assert_eq!(s.ips().len(), 2);
'''),
    dict(name="arithmetic-wrap", function="multiply",
         old="if wide > u64::MAX as u128 { u64::MAX } else { wide as u64 }", new="wide as u64",
         obligation="n == capped(a as int * b as int)", witness='''
    assert_eq!(multiply(u64::MAX, u64::MAX), 1);
    let c = Config { attempts: 1, base_seconds: u64::MAX, scale: u64::MAX, ..c };
    allowed(&mut s, c, 0, 1, 1);
    assert_eq!(s.ips()[0].deadline, Some(1));
'''),
    dict(name="ticket-reuse", function="attempt", old="self.serial += 1;", new="self.serial += 0;",
         obligation="final(self).issued(old(self), t, user, ip)", witness='''
    let old = allowed(&mut s, c, 1, 1, 1);
    allowed(&mut s, c, 1, 1, 1);
    assert!(s.success(c, 1, old));
'''),

    dict(name="lost-counter-write", function="attempt",
         old="p = record(p, c, now);\n        self.put_ip(p, c.max_ips);",
         new="p = record(p, c, now);\n        let _discarded = p;",
         obligation="final(self).ip_value(user, ip) == old(self).recorded_attempt(c, now, user, ip)", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    assert_eq!(s.ips()[0].attempts, 0);
    assert_eq!(s.ips()[0].deadline, None);
    allowed(&mut s, c, 1, 1, 1);
'''),
    dict(name="lost-user-lock", function="attempt",
         old="u.deadline = Some(add(now, c.base_seconds));", new="u.deadline = None;",
         obligation="final(self).user_value(user, now).deadline", witness='''
    let c = Config { unique_ips: 1, ..c };
    allowed(&mut s, c, 1, 1, 1);
    assert_eq!(s.attempt(c, 1, 1, 2), Decision::Deny(Denial::UserLocked));
    allowed(&mut s, c, 1, 1, 2);
'''),
    dict(name="success-removes-other-ip", function="success",
         old="self.change_ips(ticket.user, Some(ticket.ip), false, false, true);",
         new="self.change_ips(ticket.user, Some(ticket.ip), true, false, true);",
         obligation="final(self).ips_spec()[j] ==", witness='''
    allowed(&mut s, c, 1, 1, 1); allowed(&mut s, c, 1, 1, 1);
    let t = allowed(&mut s, c, 1, 1, 2);
    assert!(s.success(c, 1, t));
    assert!(!s.ips().iter().any(|p| p.live && p.key == 1));
'''),

]


def main():
    (ROOT / "reports").mkdir(exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix="lockout-mutations-", dir=ROOT / "reports"))
    print(f"Reports: {report}", flush=True)
    env = os.environ.copy()
    pins = json.loads((ROOT / "tools/verus-toolchain.json").read_text())
    env["RUSTUP_TOOLCHAIN"] = pins["rust"]
    env["CARGO_TARGET_DIR"] = str(ROOT / "target" / report.name)
    originals = {p.name: p.read_text() for p in (ROOT / "server/src").glob("*.rs")}
    summary = {"pins": pins, "source_sha256": {name: hashlib.sha256(text.encode()).hexdigest()
                for name, text in originals.items()}, "mutations": []}
    # A successful build alone does not populate all offline dev-dependencies.
    fetched, summary["fetch"] = run(["cargo", "fetch", "--locked"], report / "fetch.log", env)
    if fetched.returncode:
        raise SystemExit(f"Explicit cargo fetch failed: {report}")
    baseline, summary["baseline"] = run([sys.executable, str(RUNNER)], report / "baseline.log", env)
    if baseline.returncode or not re.search(r"verification results:: \d+ verified, 0 errors", baseline.stdout):
        raise SystemExit(f"Unmodified proof failed: {report}")
    for mutation in MUTATIONS:
        name = mutation["name"]
        mutated = in_body(originals["lockout.rs"], mutation["function"], mutation["old"], mutation["new"])
        witness = PRELUDE + mutation["witness"] + "}\n"
        (report / f"{name}.rs").write_text(mutated)
        (report / f"{name}-witness.rs").write_text(witness)
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-lockout-{name}-") as location:
            checkout = Path(location)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            shutil.copytree(ROOT / "server", checkout / "server", ignore=shutil.ignore_patterns("target", "__pycache__"))
            (checkout / "server/src/lockout.rs").write_text(mutated)
            (checkout / "server/tests/lockout_mutation_witness.rs").write_text(witness)
            runtime, runtime_info = run(["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"),
                "--locked", "--offline", "-p", "clipcascade-rs", "--test", "lockout_mutation_witness"],
                report / f"{name}-runtime.log", env)
            if runtime.returncode:
                raise SystemExit(f"Mutant did not compile/show its wrong behavior: {name}; {report}")
            proof, proof_info = run([sys.executable, str(RUNNER), "--source", str(checkout / "server/src/lib.rs")],
                report / f"{name}-proof.log", env)
            kind = mutation.get("kind", "postcondition not satisfied")
            if proof.returncode == 0 or not specific_proof_failure(proof.stdout, kind, mutation["obligation"]):
                raise SystemExit(f"Named obligation did not fail cleanly: {name}; {report}")
            summary["mutations"].append({**mutation, "kind": kind, "runtime": runtime_info, "proof": proof_info})
            (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(f"{name}: compiled witness passed; named obligation rejected", flush=True)
    for name, original in originals.items():
        if (ROOT / "server/src" / name).read_text() != original:
            raise SystemExit(f"Production source changed during run: {name}")
    print(f"{len(MUTATIONS)}/{len(MUTATIONS)} lockout mutations rejected; production sources unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
