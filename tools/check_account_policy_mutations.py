#!/usr/bin/env python3
"""Compile account lifecycle counterexamples and reject their named proof obligations.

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

PRELUDE = """use clipcascade_rs::account_policy::*;
#[test]
fn demonstrates_wrong_account_policy() {
"""
MUTATIONS = [
    dict(name="quota-equality", function="can_create", old="Some(cap) => count < cap", new="Some(cap) => count <= cap",
         obligation="allowed == (admin || maximum.is_none() || count < maximum.unwrap())",
         witness="    assert!(can_create(false, 1, Some(1)));\n"),
    dict(name="cutoff-equality", function="should_purge", old="return last < cutoff", new="return last <= cutoff",
         obligation="purge == inactive(admin, signup, login, cutoff)",
         witness="    assert!(should_purge(false, Some(1), Some(100), 100));\n"),
    dict(name="admin-purge", function="should_purge", old="if admin { return false; }", new="if false && admin { return false; }",
         obligation="purge == inactive(admin, signup, login, cutoff)",
         witness="    assert!(should_purge(true, Some(1), None, 100));\n"),
]


def main():
    (ROOT / "reports").mkdir(exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix="account-policy-mutations-", dir=ROOT / "reports"))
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
        mutated = in_body(originals["account_policy.rs"], mutation["function"], mutation["old"], mutation["new"])
        witness = PRELUDE + mutation["witness"] + "}\n"
        (report / f"{name}.rs").write_text(mutated)
        (report / f"{name}-witness.rs").write_text(witness)
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-account-policy-{name}-") as location:
            checkout = Path(location)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            shutil.copytree(ROOT / "server", checkout / "server", ignore=shutil.ignore_patterns("target", "__pycache__"))
            (checkout / "server/src/account_policy.rs").write_text(mutated)
            (checkout / "server/tests/account_policy_mutation_witness.rs").write_text(witness)
            runtime, runtime_info = run(["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"),
                "--locked", "--offline", "-p", "clipcascade-rs", "--test", "account_policy_mutation_witness"],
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
    print(f"{len(MUTATIONS)}/{len(MUTATIONS)} account-policy mutations rejected; production sources unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
