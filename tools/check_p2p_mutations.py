#!/usr/bin/env python3
"""P2P negative controls: compiled runtime witnesses and named proof failures.

Uses disposable full-package copies and the pinned offline Verus runner. No
production mutation, shared Python environment changes, or network services.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile

from check_state_mutations import in_function, replace_once, run, specific_proof_failure

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "server/src/p2p.rs"
RUNNER = ROOT / "tools/verify_verus.py"
PRELUDE = '''use crate::p2p::*;
const LIMITS: Limits = Limits { global: None, per_user: None };
fn add(c: &mut Core, user: u64, event: u64, connection: u64, uuid: u128) -> Key {
    let l = c.register_login(user, event).unwrap();
    c.connect(l,connection,uuid,LIMITS).unwrap()
}
#[test]
fn wrong_behavior_is_reachable() {
    let mut c = Core::new();
'''

MUTATIONS = [
    dict(name="snapshot-foreign", function="snapshot", old="if p.live && p.user == user {", new="if p.live {",
         kind="invariant not satisfied at end of loop body", obligation="out@.contains(p)",
         witness="add(&mut c,8,1,1,11); assert_eq!(c.snapshot(7).len(),1);"),
    dict(name="snapshot-incomplete", function="snapshot", old="if p.live && p.user == user {", new="if false && p.live && p.user == user {",
         kind="invariant not satisfied at end of loop body", obligation="out@.contains(p)",
         witness="add(&mut c,7,1,1,11); assert!(c.snapshot(7).is_empty());"),
    dict(name="duplicate-uuid", function="connect", old="if p.uuid == uuid || (p.live && p.key.connection == connection)", new="if p.live && p.key.connection == connection",
         kind="invariant not satisfied at end of loop body", obligation="self.peers@[j].uuid != uuid",
         witness="add(&mut c,7,1,1,11); add(&mut c,7,1,2,11); assert_eq!(c.peers()[0].uuid,c.peers()[1].uuid);"),
    dict(name="stale-disconnect", function="disconnect",
         old="if !self.is_live(key) { return false; }",
         new="""let mut key = key;
        let mut index = 0;
        while index < self.peers.len()
            invariant index <= self.peers.len(), *self == *old(self), self.well_formed(),
            decreases self.peers.len() - index,
        {
            if self.peers[index].live && self.peers[index].key.connection == key.connection {
                key = self.peers[index].key;
                break;
            }
            index += 1;
        }
        if !self.is_live(key) { return false; }""",
         kind="postcondition not satisfied", obligation="changed == old(self).live(key)",
         witness="let old=add(&mut c,7,1,1,11); c.disconnect(old); let new=add(&mut c,7,1,1,12); assert!(c.disconnect(old)); assert!(!c.is_live(new));"),
    dict(name="revoked-auth-replay", function="register_login", old="l.user == user && l.valid", new="l.user == user",
         kind="postcondition not satisfied", obligation="match id",
         witness="let l=c.register_login(7,1).unwrap(); c.revoke_login(l); assert_eq!(c.register_login(7,1),Some(l));"),
    dict(name="revocation-keeps-peer", function="revoke_login", old="Peer { live: false, ..p }", new="Peer { live: true, ..p }",
         kind="invariant not satisfied at end of loop body", obligation="if j < i && old(self).peers@[j].login == login",
         witness="let k=add(&mut c,7,1,1,11); c.revoke_login(0); assert!(c.is_live(k));"),
    dict(name="revoke-foreign-user", function="revoke_user", old="if self.logins[i].user == user", new="if true",
         kind="invariant not satisfied at end of loop body", obligation="if j < i && old(self).logins@[j].user == user",
         witness="let k=add(&mut c,8,1,1,11); c.revoke_user(7); assert!(!c.is_live(k));"),
    dict(name="route-foreign", function="route", old="p.live && p.user == user && p.uuid == target", new="p.live && p.uuid == target",
         kind="postcondition not satisfied", obligation="ensures match d",
         witness="let k=add(&mut c,7,1,1,11); add(&mut c,8,2,2,12); assert!(c.route(k,12,Kind::Offer,0).is_some());"),
    dict(name="route-incomplete", function="route", old="p.live && p.user == user && p.uuid == target", new="false && p.live && p.user == user && p.uuid == target",
         kind="invariant not satisfied at end of loop body", obligation="!self.eligible(sender, target, self.peers@[j])",
         witness="let k=add(&mut c,7,1,1,11); assert!(c.route(k,11,Kind::Offer,0).is_none());"),
    dict(name="pending-revoked-sender", function="delivery_is_current", old="self.is_live(d.sender)", new="d.sender.generation < self.peers.len()",
         kind="postcondition not satisfied", obligation="ensures ok == (self.live(d.sender)",
         witness="let a=add(&mut c,7,1,1,11); add(&mut c,7,2,2,12); let d=c.route(a,12,Kind::Offer,0).unwrap(); c.revoke_login(0); assert!(c.delivery_is_current(&d));"),
    dict(name="assignment-order", function="join", old="effects.push(Effect::AssignedId { target: k, uuid });", new="effects.push(Effect::PeerList { target: k, peers: self.snapshot(self.peers[k.generation].user) });",
         kind="postcondition not satisfied", obligation="match result.0",
         witness="let l=c.register_login(7,1).unwrap(); let (_,e)=c.join(l,1,11,LIMITS); assert!(matches!(e[0],Effect::PeerList{..}));"),
    dict(name="quota-off-by-one", function=None, old="Some(n) => count < n }\n}", new="Some(n) => count <= n }\n}",
         kind="postcondition not satisfied", obligation="ensures ok == (match cap",
         witness="let l=c.register_login(7,1).unwrap(); assert!(c.connect(l,1,11,Limits { global:None,per_user:Some(0) }).is_some());"),
    dict(name="token-config-substitution", function=None,
         old="Self { rate, credit: (rate as u64) * 1000, last_ms: now_ms }",
         new="Self { rate: if rate == 1 { 2 } else { rate }, credit: (rate as u64) * 1000, last_ms: now_ms }",
         kind="postcondition not satisfied", obligation="b.rate_spec() == rate",
         witness="let mut b=Bucket::new(1,0); assert!(b.consume(0)); assert!(b.consume(500));"),
    dict(name="token-undercharge", function="consume", old="self.credit -= 1000;", new="self.credit -= 999;",
         kind="postcondition not satisfied", obligation="final(self).credit_spec() ==",
         witness="let mut b=Bucket::new(1,0); assert!(b.consume(0)); assert_eq!(b.available_millitokens(),1);"),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--only", action="append", choices=[m["name"] for m in MUTATIONS],
                        help="run named controls only; omission runs the complete set")
    args = parser.parse_args()
    selected = [m for m in MUTATIONS if not args.only or m["name"] in args.only]
    (ROOT / "reports").mkdir(exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix="p2p-mutations-", dir=ROOT / "reports"))
    print(f"Reports: {report}", flush=True)
    pins = json.loads((ROOT / "tools/verus-toolchain.json").read_text())
    env = os.environ.copy()
    env["RUSTUP_TOOLCHAIN"] = pins["rust"]
    # Cargo releases its build lock before executing tests. Sharing a target
    # directory with normal tests or another mutation run can race executable
    # replacement, even though the source trees themselves are isolated.
    env["CARGO_TARGET_DIR"] = str(ROOT / "target/p2p-mutations" / report.name)
    sources = sorted((ROOT / "server/src").rglob("*.rs"))
    hashes = {str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sources}
    summary = {"pins": pins, "source_sha256": hashes, "mutations": []}
    baseline, summary["baseline"] = run([sys.executable, str(RUNNER)], report / "baseline.log", env)
    if baseline.returncode or not re.search(r"verification results:: \d+ verified, 0 errors", baseline.stdout):
        raise SystemExit(f"Baseline failed: {report}")
    original = SOURCE.read_text()
    for mutation in selected:
        name = mutation["name"]
        mutant = (in_function(original, mutation["function"], mutation["old"], mutation["new"])
                  if mutation["function"] else replace_once(original, mutation["old"], mutation["new"]))
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-p2p-{name}-") as directory:
            checkout = Path(directory)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            shutil.copytree(ROOT / "server", checkout / "server")
            (checkout / "server/src/p2p.rs").write_text(mutant)
            (checkout / "server/tests/p2p_mutation_witness.rs").write_text(PRELUDE + mutation["witness"] + "\n}\n")
            with (checkout / "server/src/lib.rs").open("a") as library:
                library.write('\n#[cfg(test)]\n#[path = "../tests/p2p_mutation_witness.rs"]\nmod p2p_mutation_witness;\n')
            runtime, runtime_info = run(["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"),
                "--locked", "--offline", "-p", "clipcascade-rs", "--lib", "p2p_mutation_witness::wrong_behavior_is_reachable"], report / f"{name}-runtime.log", env)
            witness_ran = re.search(
                r"test p2p_mutation_witness::wrong_behavior_is_reachable \.\.\. ok", runtime.stdout)
            if runtime.returncode or not witness_ran:
                print(runtime.stdout, file=sys.stderr, flush=True)
                raise SystemExit(f"Runtime witness failed or was not executed: {name}; {report}")
            proof, proof_info = run([sys.executable, str(RUNNER), "--source", str(checkout / "server/src/lib.rs")],
                                   report / f"{name}-proof.log", env)
            if proof.returncode == 0 or not specific_proof_failure(proof.stdout, mutation["kind"], mutation["obligation"]):
                raise SystemExit(f"Named proof failure missing: {name}; {report}")
            summary["mutations"].append({**mutation, "runtime": runtime_info, "proof": proof_info})
            (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
            print(f"{name}: witness passed; named proof failed", flush=True)
    for path, digest in hashes.items():
        if hashlib.sha256((ROOT / path).read_bytes()).hexdigest() != digest:
            raise SystemExit(f"Production changed: {path}")
    print(f"{len(selected)}/{len(selected)} selected P2P mutations detected; production unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
