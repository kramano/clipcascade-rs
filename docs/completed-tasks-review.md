# Completed-task integration review

Review date: 2026-12-09. Base: `0bf1503e801264490c90752c806a11d1f704218f`.
The four completed tasks were reviewed together on `codex/completed-tasks-review`:

| Task | Reviewed feature commit |
| --- | --- |
| Durable HTTP sessions | `e70b84b5c2a1de08bae3033865fae0000e4011fc` |
| Bounded lockout core | `34db1ecee11b75960748bc8ddf7f9cd85ecbcd0c` |
| Java P2P wire contract | `65ed91dc4b86874f4196c23a57be3afa2e7b3535` |
| Upstream issue analysis | `e123403a5bb3f51158fc79623ef3cde7dd8f47ff` |

The merge point before review corrections is `4c9f83431f190ab583ea384eb516f2c283871eee`.
Earlier completed implementation tasks were already ancestors of the base and
were not merged again. Historical benchmark/desktop branches are outside this batch.

## Review and corrections

Reviewed grant issuance/restore/revocation through the actual auth owner, SQL
commit ordering, middleware record encoding, migration/startup, account version
checks, local expiry and fresh Core bindings after restart. Controlled component
tests cover late saves, cancelled requests and loss of RAM after a committed revoke.
No production-code defect requiring a change was found in this review.

Reviewed the lockout executable bodies and adjacent specifications, its independent
map/event model and mutation witnesses: inclusive deadlines, threshold attempts,
unique-IP overflow, saturating durations, stale success tickets, foreign-user
isolation and capacity/cleanup. Proofs apply to these synchronous bodies, not an
HTTP adapter. No new proof assumptions or weakened assertions were introduced.

Reviewed P2P runner selection/report identity checks, profile isolation, client
framing/negative observations, generated/replay ownership, revocation and cleanup.
Compared routing, rate limiting and connection admission with the pinned Java
source. The known zero-user-cap and upgrade/revocation defects remain explicit
strict correctness suites; they are not included in the passing Java compatibility
selection and are not hidden with skip/xfail.

Corrections made during integration:

- A reconnect/logout test copied the cookie after logout, allowing it to check an
  empty credential. It now freezes and checks the active cookie before logout,
  then replays that exact credential after restart. The independent mutation-route
  scenarios already captured their cookies correctly.
- Clamp the expiry test's remaining sleep to zero so scheduling across its deadline
  cannot pass a negative duration to `sleep`.
- Add Rust durable-session tests, lockout mutation checks, and a separate Java
  durable/P2P/limit/rate job to CI. Preserve the macOS 15 runner and explicit Cargo
  dependency fetch before offline mutations. Include nested Rust test files in
  the formatting gate.
- Update README, architecture, auth, compatibility, structure, test/proof guidance
  and implementation progress to describe the integrated feature boundaries.

The upstream issue report retains its dated baseline rather than rewriting its
historical evidence as a current claim. Its integration note identifies the new
status. The recorded inventory is internally consistent: 12 issues, 9 excluded
PRs and 45 comments. Local source was checked for the client login-material
conditions and P2P behavior. The GitHub inventory was not refreshed in this review;
no client issue is newly claimed fixed by server-side persistence.

## Validation

All checks below were executed on the integrated code, using disposable accounts,
databases and ports. No failing assertions were weakened and no tests were skipped.
Java source, manifest/JAR pins and migration 0001 are unchanged.

| Check | Result | Local evidence |
| --- | --- | --- |
| Cargo workspace tests | 170 passed | `reports/completed-tasks-review/completed-review-cargo.log` |
| fmt, included-module rustfmt, strict Clippy | Passed | `reports/completed-tasks-review/completed-review-clippy.log` |
| Cargo package, including build of packaged source | Passed, offline with allow-dirty before final commit | `reports/completed-tasks-review/completed-review-package.log` |
| Harness tests | 178 passed | `reports/completed-tasks-review/completed-review-harness.log` |
| Rust full memory/P2S suite, properties/replay and harness | 477 passed | `reports/rust-all-n41ecuba/rust.xml` |
| Rust reference-defect regressions | 18 passed | `reports/rust-regressions-lh5tftnq/rust.xml` |
| HTTP/WebSocket process lifecycle | 6 passed | `reports/completed-tasks-review/completed-review-lifecycle.log` |
| Rust durable clean/crash restart suite | 25 passed | `reports/sessions-rust-h56lwndm/sessions.xml` |
| Java durable suite, H2 WRITE_DELAY=0 | 25 passed | `reports/sessions-java-yubhpeos/sessions.xml` |
| Java P2P fixed/generated/replay and real heartbeat | 47 passed | `reports/p2p-pe806jhl/p2p.xml` |
| Java P2P six capacity and three rate matrix points | 24 passed | Nine report paths in the evidence JSON |
| Whole production library Verus | 196 verified, 0 errors | `reports/completed-tasks-review/completed-review-verus.log` |
| Lockout mutation controls | 14/14: compiled wrong-behavior witnesses and named proof failures | `reports/lockout-mutations-epbp_k5i/summary.json` |

[Committed validation summary and source hashes](evidence/completed-tasks-review-2026-12-09.json)
retain the report paths and binary identities. Raw logs remain under ignored
`reports/completed-tasks-review/`; the per-run directories contain JUnit, runner
metadata and lifecycle records. Older mutation families were not rerun locally:
their synchronous source is unchanged, the complete library proof passed, and
all families remain configured in CI.

Initial restricted-sandbox network attempts could not bind localhost sockets;
the listed successful runs used approved loopback access. A private Python
environment was created because the checkout's existing environment lacked
Hypothesis. Its Python 3.9/LibreSSL warning is recorded, not suppressed; these
runs use local HTTP. Package preparation initially lacked network access and
then completed from the existing cache with `--offline`.

The review has no unresolved merge blockers. Hosted CI results are separate from
these local results; the updated workflow has been parsed and its new commands
were exercised locally. No claim of an already-completed hosted run is made.

## Scope and remaining work

Memory sessions remain the default. Durable sessions support one Rust process on
SQLite; process-crash tests do not establish storage-device power-loss guarantees.
The pure lockout core is not yet enforced by HTTP login, and the P2P core has no
Rust WebSocket adapter. The new P2P tests establish signaling behavior, not WebRTC
or client encryption. PostgreSQL and an external STOMP broker remain optional
profiles, not v1 blockers. Existing process-lifetime Core history retention is
unchanged.
