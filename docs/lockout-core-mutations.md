# Lockout core proof and mutation report

Local validation on 2026-12-09, `aarch64-apple-darwin`, branch `codex/lockout-core`.
Base: `0bf1503e801264490c90752c806a11d1f704218f`. These are fresh results from
this worktree; no hosted CI or HTTP lockout integration is claimed.

## Candidate and tool identity

`server/src/lockout.rs` SHA-256:
`f45a5b5d6e6ec1dd61f5ee2ddaef593c45e528a35eb9f10a69ade906e2010cb3`

Rust/Cargo 1.100.0; Verus 0.2026.11.29.f823b28, commit
`f823b28ad5034dfc7cd88674241558cf543682e0`; vstd
`=0.0.0-2026-11-29-0413`. The existing runner checks these unchanged pins.
The network installation attempt could not resolve GitHub. A private copy of the
already available pinned distribution was used instead: the archive checksum
and all 11 installed archive files were checked against the pinned ZIP.
Integrity evidence: `reports/lockout-reference/verus-integrity.json`.

## Executed validation

| Command | Result |
| --- | --- |
| `cargo fetch --locked` | Exit 0, explicitly before offline witnesses |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Exit 0, no warnings |
| `cargo test --workspace --locked` | Exit 0, 154 passed, 0 failed/ignored |
| `python3 tools/verify_verus.py` | Exit 0, 196 verified, 0 errors, `--no-cheating` |
| `python3 tools/check_lockout_mutations.py` | Exit 0, 14/14 compiled witnesses and named rejections |
| `javac` and `java` for the reference service probe | Exit 0, 10 assertions including 3 confirmed defects |
| Python runner byte compilation with a worktree-local cache | Exit 0 |

Cargo groups: 3 library unit tests, 108 binary tests, 4 extension tests,
10 fixed lockout tests, 1 lockout model test, 8 P2P tests, 13 recipient tests and
7 state tests. The lockout model executes 256 fresh sequences of 1–249 commands.
Time is explicit, including rollback and maximum values; no lockout test sleeps.
One library unit test reaches ticket-serial exhaustion directly.

The freshly checked original library before adding the module reported 151
verified items; the final library reports 196. These verifier counts are not
counts of HTTP scenarios or a proof of the async server. `attempt` has an explicit
bounded SMT resource limit of 30 instead of the default 10 for its composed
collection-update postconditions. An earlier negative run hit the default limit
in this function alongside the intended failure and was correctly rejected by
the harness. The final run has no resource-limit, syntax or compiler errors. Additional
proof clauses may fail as a consequence of the same mutant. No
postcondition was weakened and no assumption or external body was introduced.

## Negative controls

Each mutant copies the real production package into a disposable directory.
A Cargo integration test first compiles and observes the deliberately wrong
behavior. Then the full copied library is checked by Verus, and the harness
requires the named diagnostic below. Syntax/type/unsupported errors, timeout,
resource exhaustion and an unrelated failure alone cannot satisfy the guard.
The normal full library must verify before any mutant runs. Each invocation
uses its own report-specific Cargo target directory and performs an explicit
`cargo fetch --locked` before its offline witness builds.

| Mutation | Required failed obligation | Diagnostic |
| --- | --- | --- |
| `inclusive-deadline` | `yes == locked(deadline, now)` | postcondition not satisfied |
| `ip-threshold` | `out.attempts == if ip.attempts as int + 1 >= c.attempts` | postcondition not satisfied |
| `unique-ip-limit` | `deny == (!seen && count >= limit)` | postcondition not satisfied |
| `duration-scaling` | `out.deadline == if ip.attempts as int + 1 >= c.attempts` | postcondition not satisfied |
| `stale-success` | `ok == (c.valid() && old(self).current(ticket))` | postcondition not satisfied |
| `foreign-ip-reset` | `0 <= j < i ==> self.ips@[j] ==` | invariant not satisfied at end of loop body |
| `unlock-keeps-deadline` | `out == (Ip { deadline: None, ..ip })` | postcondition not satisfied |
| `cleanup-active-lock` | `removed == old(self).removable(c, now, user)` | postcondition not satisfied |
| `ip-capacity` | `old(self).ips.len() <= cap ==> final(self).ips.len() <= cap` | postcondition not satisfied |
| `arithmetic-wrap` | `n == capped(a as int * b as int)` | postcondition not satisfied |
| `ticket-reuse` | `final(self).issued(old(self), t, user, ip)` | postcondition not satisfied |
| `lost-counter-write` | `final(self).ip_value(user, ip) == old(self).recorded_attempt(c, now, user, ip)` | postcondition not satisfied |
| `lost-user-lock` | `final(self).user_value(user, now).deadline` | postcondition not satisfied |
| `success-removes-other-ip` | `final(self).ips_spec()[j] ==` | postcondition not satisfied |

The final three controls check composition: dropping the stored counter update,
dropping the user-wide deadline, or deleting unrelated same-user IP history
must fail even when the individual arithmetic/reset helpers are correct.

Raw source hashes, commands, timings, compiler/runtime logs, Verus diagnostics,
mutated sources and witness sources are retained under
`reports/lockout-mutations-8x7_z_e1/`; the machine-readable result is
`reports/lockout-mutations-8x7_z_e1/summary.json`. All production source files
were checked unchanged after the run. Earlier development reports are not
counted as final validation. Cargo/Verus logs and a compact summary are under
`reports/lockout-core-validation/`. These ignored local artifacts are not
published CI artifacts.

## Reference and integration boundary

The unchanged source pin and release-JAR manifest were independently checked.
The disposable service probe uses OpenJDK 25.0.2; its manifest, probe hash and
results are in `reports/lockout-reference/{reference-manifest.json,run.json,probe.log}`.
It confirms the threshold behavior and three Java defects (late-success reset,
duration overflow and success after tracker deletion). See
[the contract and adapter requirements](lockout-core.md) for exact deviations,
reproduction commands, key/time/capacity semantics and proof limitations.

Only `server/src/lib.rs` needs a shared integration edit: retain `pub mod lockout`
alongside other modules. Add the new mutation command to the chosen existing
proof CI job during integration, preserving its fetch and macos-15 setup.
The reusable Java probe is optional reference evidence, not a production or CI
dependency. No other runner, workflow, dependency, auth/HTTP, DB or P2P file is
changed. **The actual HTTP login is still not protected by this module.**
