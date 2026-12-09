#!/usr/bin/env python3
"""Check proof sensitivity in disposable copies; keep diagnostics in reports/.

Each mutant must compile and demonstrate the intended wrong runtime behavior,
then fail the specific soundness/completeness proof assertion. A compiler error,
missing verifier, timeout or failure of the unmodified proof is not success.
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

WITNESS = '''use clipcascade_rs::recipients::*;
#[test]
fn mutation_really_changes_delivery() {
    let publish = LegacyPublish {
        user_id: 10, sender_id: 1, sender_login_valid: true,
        no_self_echo: false, content_size: None,
    };
    let connections = [ConnectionSnapshot {
        id: 2, user_id: USER, login_valid: true,
        subscribed: true, receive_limit: None,
    }];
    assert_eq!(select_legacy_recipients(&publish, &connections), EXPECTED);
}
'''


def run(command, log, env):
    started = time.monotonic()
    try:
        result = subprocess.run(command, cwd=ROOT, env=env, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                timeout=180)
    except subprocess.TimeoutExpired as error:
        log.write_text(str(error))
        raise SystemExit(f"Timed out (not a proof result): {log}") from error
    log.write_text(result.stdout)
    return result, {"command": command, "exit_status": result.returncode,
                    "seconds": round(time.monotonic() - started, 3), "log": log.name}


def main():
    reports = ROOT / "reports"
    reports.mkdir(exist_ok=True)
    report = Path(tempfile.mkdtemp(prefix="verus-mutations-", dir=reports))
    print(f"Reports: {report}", flush=True)
    env = os.environ.copy()
    pins = json.loads((ROOT / "tools/verus-toolchain.json").read_text())
    env["RUSTUP_TOOLCHAIN"] = pins["rust"]
    env["CARGO_TARGET_DIR"] = str(ROOT / "target/verus-mutations")
    original = (ROOT / "server/src/recipients.rs").read_text()
    summary = {"pins": pins, "source_sha256": hashlib.sha256(original.encode()).hexdigest(),
               "mutations": []}
    baseline, summary["baseline"] = run(
        [sys.executable, str(RUNNER)], report / "baseline.log", env)
    if baseline.returncode != 0 or not re.search(r"verification results:: \d+ verified, 0 errors", baseline.stdout):
        raise SystemExit(f"Unmodified proof did not pass: {report / 'baseline.log'}")

    mutations = [
        ("foreign-user", "&& c.user_id == publish.user_id", "&& true",
         "99", "vec![2]", "assert(eligible(*publish, *c));"),
        ("lost-recipient", "result.push(c.id);", "// deliberately omit the eligible recipient",
         "10", "Vec::<ConnectionId>::new()", "implies result@.contains(connections@[j].id)"),
    ]
    for name, old, new, user, expected, obligation in mutations:
        if original.count(old) != 1:
            raise SystemExit(f"Mutation anchor changed: {name}")
        with tempfile.TemporaryDirectory(prefix=f"clipcascade-{name}-") as location:
            checkout = Path(location)
            for file in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
                shutil.copy2(ROOT / file, checkout / file)
            # The runtime witness builds the real package, including its binary.
            # Keep compile-time resources (SQL migrations, HTML, etc.) alongside it.
            shutil.copytree(ROOT / "server", checkout / "server",
                            ignore=shutil.ignore_patterns("target", "__pycache__"))
            source = checkout / "server/src/recipients.rs"
            source.write_text(original.replace(old, new))
            (checkout / "server/tests").mkdir(exist_ok=True)
            (checkout / "server/tests/mutation_witness.rs").write_text(
                WITNESS.replace("USER", user).replace("EXPECTED", expected))
            runtime, runtime_info = run(
                ["cargo", "test", "--manifest-path", str(checkout / "Cargo.toml"),
                 "--locked", "--offline", "-p", "clipcascade-rs", "--test", "mutation_witness"],
                report / f"{name}-runtime.log", env)
            if runtime.returncode != 0:
                print(runtime.stdout, file=sys.stderr, flush=True)
                raise SystemExit(f"Mutant did not compile/demonstrate its wrong behavior: {name}; {report}")
            proof, proof_info = run(
                [sys.executable, str(RUNNER), "--source", str(checkout / "server/src/lib.rs")],
                report / f"{name}-proof.log", env)
            errors = re.findall(r"^error(?:\[[^]]+\])?: (.+)$", proof.stdout, re.MULTILINE)
            assertion_blocks = proof.stdout.split("error: assertion failed\n")[1:]
            specific_failure = any(obligation in block.split("\nerror:")[0] for block in assertion_blocks)
            compiler_error = any(not (error == "assertion failed" or
                                     error.startswith("invariant not satisfied") or
                                     error == "postcondition not satisfied" or
                                     error.startswith("aborting due to")) for error in errors)
            if (proof.returncode == 0 or compiler_error or not specific_failure
                    or not re.search(r"verification results:: \d+ verified, [1-9]\d* errors", proof.stdout)):
                raise SystemExit(f"Expected proof obligation did not fail cleanly: {name}; {report}")
            summary["mutations"].append({"name": name, "replace": old, "with": new,
                                         "obligation": obligation, "runtime": runtime_info,
                                         "proof": proof_info})
            print(f"{name}: runtime witness passed; intended proof assertion rejected", flush=True)
    if (ROOT / "server/src/recipients.rs").read_text() != original:
        raise SystemExit("Production source changed during the mutation run")
    (report / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print("2/2 negative mutations detected; production source unchanged.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
