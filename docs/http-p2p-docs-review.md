# Independent HTTP/P2P/documentation integration review

Review date: 2026-12-09, America/Argentina/Buenos_Aires. This is a local review
and test integration, not authorization to merge main, push or publish.

## Findings first

### P2 — local correction prepared; hosted validation pending: paused clock during SQLite I/O

Locations: `server/src/durable_session_tests.rs:509` and `:535`.
The existing Linux `Check` run for the common base failed in
`expired_local_binding_cannot_renew_a_grant_then_revive_after_restart` and
`expiry_between_sql_renewal_and_local_admission_deletes_the_renewed_grant` with
`Storage(PoolTimedOut)`. The first await unwrap was at base line 38; the second
was at base line 532 (before this integration's added credential fixture fields).
Reproduction entry point: `cargo test --workspace --locked` on the configured
Ubuntu runner. [Observed job](https://github.com/kramano/clipcascade-rs/actions/runs/48437035731/job/148778456820)
reported 122 passed / 2 failed in the binary target; package verification was skipped.

Both tests pause Tokio time, advance the Core clock, and then await real SQLite
work before resuming time. The likely mechanism is automatic virtual-time advance
while the external SQLite worker has not completed, allowing the pool timeout to
win. This causal explanation is an inference from the code and failure, not a
reproduced Linux diagnosis. It is present at `c125bd0` and was not introduced by
these features. The local integrated macOS Cargo run passes both tests.
Recommendation: keep the existing SQL/oneshot schedule and expiry/restart
assertions, resume Tokio time after the explicit clock advance and before the
SQLite-await boundary, then validate repeatedly on Linux. Do not add retries,
ignore attributes, arbitrary sleeps or relaxed assertions. No production failure
or durable-session correctness defect is established by this CI failure.

The follow-up correction resumes Tokio time immediately after the explicit
advance, before awaiting `restored` or releasing the post-renewal oneshot gate.
The advanced monotonic instant is retained; every expiry, denied restoration and
post-restart assertion is unchanged. Production code, SQL, timeouts and workflow
selections are unchanged. This removes the paused-clock/real-worker overlap in
these two tests; it does not claim an observed successful Linux rerun.

The original tests passed 10 focused macOS executions (five of each), so the
Linux failure was not reproduced locally. Follow-up validation passed 191 workspace tests, strict Clippy, both formatting
checks and 40 focused executions (20 of each test), without failures. Exact
commands and changed source hashes are recorded in the
[CI follow-up evidence](evidence/http-p2p-ci-followup-2026-12-09.json).
The original review evidence below remains a snapshot of its original source.
Hosted validation remains pending: this branch has not been pushed. The earlier
base's passing jobs and the local correction are not a green hosted CI result.

### P3 — fixed: included test escaped the formatting gate

`server/src/delivery_extended_tests.rs:20` in the HTTP feature had incorrect
indentation on the new `client_ip` field. `cargo fmt --all -- --check` passed
because this `include!` file was outside its traversal, and the explicit CI list
also omitted it. Running `rustfmt --edition 2024 --check server/src/*tests.rs
server/src/auth_sessions.rs` reproduced the failure. Review commit `72a56c8`
fixes only whitespace and checks every test module in that directory in CI.
No assertion or production behavior changed.

No new production correctness defect was identified in the reviewed feature
diffs or their integration. This is bounded review evidence, not proof of absence
of bugs. Merge readiness remains conditional on validating the CI correction on the
intended hosted revision; the currently observed hosted run is still red.

## Exact inputs and isolated integration

| Input | Exact revision |
| --- | --- |
| Common base | `c125bd07c6eea9f64066316ed0cc29680ff4a2ef` |
| HTTP lockout/trusted IP | `eea455ec685d55333e1808c1291daf27abc55ff4` |
| P2P network adapter | `c62aab2bb01289d5c9aa9c7eb3dd249cb3f7ca5d` |
| Documentation baseline audit | `039f702b360d56aea145aa65cbb555b47841d529` |
| Three-input merge | `5b30f13c1615389cf6b8a5b8ba9ef7aba7b9667f` |
| Runtime tree plus included-format correction | `72a56c8` |

Checkout: `/private/tmp/clipcascade-http-p2p-docs-review`; branch:
`codex/http-p2p-docs-review`. The three source checkouts were clean, and their HEADs
matched the supplied identities before exact-SHA local fetches. Each diff was
reviewed against the common base before integration. The common checkout and
main were not used as the working tree for changes.

The P2P merge had conflicts in `config.rs`, `main.rs` and `restart_server.py`.
Resolution retained both config blocks/modules, `open_with_policy`, TCP
`ConnectInfo`, P2P/P2S mode selection, and both restart-fixture option sets.
Two new P2P `Credentials` test constructions also needed `client_ip`.
`auth.rs`, `http.rs`, `delivery.rs`, HTTP fixtures and workflow merged automatically
and were inspected for preservation of both functions. No implementation redesign
or silent production bug fix was made. Exact feature commits remain ancestors.

Java source/submodule and manifest/JAR pins, Cargo dependencies, migrations,
synchronous core bodies and proof specifications were preserved. The lockout
feature changes only the core module's obsolete introductory comment.

## Review of HTTP lockout and trusted IP

Traced real HTTP form extraction through `Attempt`, canonical username interning,
policy ticket, outside-owner bounded Argon2 verification, authoritative
account ID/enabled/version recheck, one-use policy success, session admission and
durable grant persistence. Attempt precedes hashing, including unknown/disabled
valid names; policy denial does not wait for a hash permit. Owner identity prevents
foreign-instance ticket use. Later attempts, unlock and successful cleanup make
old successes inert; account mutations and explicit user/global revocation change
authority before success can reset history. Existing sessions are not revoked by
new failed login attempts. Persistence restoration is not a password attempt.

Inspected exact IP identity, IPv4-mapped IPv6 normalization, trusted-chain reverse
walk, full-header validation, duplicate/malformed/oversized rejection, ignored
untrusted forwarded headers and the TCP service's ConnectInfo installation.
Read the pinned Java resolver to confirm its unsafe caller-header authority;
Rust deliberately does not reproduce it. Unlock rechecks actor authority and
retains the documented permission, CSRF, body and response semantics.

Tests cover thresholds, equality at deadlines, saturation, latest/one-use tickets,
concurrent/stale callbacks, mutations, unknown names, username/IP capacity,
retention and bounded slot cleanup. Policy storage and the 128-command mailbox
are bounded; four active hash jobs do not bound every HTTP connection or waiting
hash request. Full histories deny allocation instead of evicting protection.
Trackers are process-local in both memory and durable session modes; no persistence
or distributed-lockout claim is made.

## Review of P2P and combined authority

Traced HTTP login to authenticated upgrade, reservation under the shared auth
owner, fresh epoch/UUID/Key, ordered assignment/list/signaling queues, both-endpoint
authorization/deadline checks and revision-gated `start_send`. Revoke and writer
admission share the short synchronous mutex; neither awaits network I/O under it.
Already admitted bytes cannot be recalled. Logout, account/global mutations and
expiry reach both P2S and P2P state. Restored grants create fresh bindings; old UUIDs,
authorizations and stale close events cannot address replacements.

Inspected canonical sender handling, same-user routing, exact UUID syntax,
message/byte reservations across connection/user/process scopes, overflow cleanup,
cancelled open replies, separate close signal, transport timeout and lease Drop.
Controlled sink tests exercise revocation after poll-ready waiting, both endpoint
changes, expiry, broken/stalled writes and release of actual reservations. Queue
bounds do not bound core tombstone history, full-room snapshots or total RSS.
Rate accounting consumes nonempty messages before parse; empty messages bypass it.
Heartbeat uses real 40-second pings and strictly greater than 120-second pong age,
with final ping then close 1001. Policy/authority denials close 1008.

Added `tests/p2p_sessions/test_lockout_integration.py`: the same independent
network assertions exercise failed-login lockout while an existing peer keeps
signaling, explicit admin unlock, fresh peer identity after restart, memory versus
durable cookie recovery and post-restart logout. Each HTTP response or ordered
signal is the observation boundary; no random sleeps establish the races.

## Test oracle and documentation review

Shared HTTP/P2P/session tests use HTTP/WebSocket only, without server imports,
database reads or implementation-language branches. Launch differences remain
in tools. No skip/xfail was added. Canonical forwarding tests require exact
original bytes; absent/null/forged/object sender cases moved to a separate strict
12-case spoofing suite, preserving the stronger requirement rather than deleting
coverage. Java forwards the original claimed sender and has the first-room
per-user-zero-cap defect; pinned source inspection confirms both paths.

The heartbeat change removes an invalid ordering requirement across independent
TCP sockets. It still requires exact survivor membership, close 1001 after >120s
and by 165s, at least three pings per socket, 36–44s intervals and a responsive
survivor. BrokenPipe handling retains a Close code already read; it does not
reinterpret EOF as the required Close. Offline tests cover failed close replies.
Capacity tests preserve admission limits and eventual reusable capacity.

The documentation-only input correctly describes `c125bd0`; its absent-adapter
wording was not a defect on its own base. This integration refreshes README,
crate README, architecture, structure, compatibility, HTTP routes/configuration,
testing/release guidance, remaining-work tables, durable sessions and core/wire
contracts. The earlier sender-preservation policy is explicitly superseded by
the canonical-sender correction. Original audit, evidence dates/SHAs/counts and
historical experiment reports remain identified as historical.

## Validation and retained evidence

The committed [evidence summary](evidence/http-p2p-docs-review-2026-12-09.json)
records exact commands, exit codes, JUnit counts and case-identity hashes, 125
tracked input hashes, per-run binary hashes, lifecycle outcomes and proof controls.
The original complete reviewed source/test revision is
`711ef574ea9044f020b28a19515256ab92a4eb4a`. The original evidence commit changed only
this report and its summary. The subsequent CI follow-up changes only the two
durable test schedules, as described above; production Rust remains identical
to `72a56c8`.
Runs started at `72a56c8` may report a dirty tree while documentation and the two
external integration tests were being prepared; they are not mislabeled as clean
final-HEAD runs. Final Cargo/package checks ran after `711ef57` was committed.
Individual builds produced different binary hashes; each runner's observation is
retained and no byte-for-byte reproducible-build claim is made.

All commands run from the review checkout. Python below is `.venv/bin/python`
with the existing complete review environment; `--locked --offline` reuses cached
Cargo dependencies. Dates are local; elapsed times under concurrent validation
are not benchmarks.

| Selection / command | Observed result |
| --- | --- |
| `cargo fmt --all -- --check`; `rustfmt --edition 2024 --check server/src/*tests.rs server/src/auth_sessions.rs` | Both pass, including out-of-line include modules |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Pass |
| `cargo test --workspace --locked` | 191 passed (3 library, 145 binary, 43 external); 0 failed/ignored |
| `cargo package -p clipcascade-rs --locked --offline` | Package plus package verification build pass |
| `python -m pytest tests/harness -q` | 184 passed |
| `python tools/check_http_lifecycle.py` | 6 passed |
| `python tools/run_rust.py --suite all` | 483 passed: 299 contract + 184 harness, 0 skipped; local generated budget completed 48 examples across 12 parametrizations |
| `python tools/run_rust.py --suite regressions` | 18 passed, 0 skipped |
| `python tools/run_lockout.py --server rust` and `--server java` | 5 shared passed each, identical case identities |
| `python tools/run_lockout.py --server rust --suite regressions` | 3 passed |
| Same strict lockout selection on Java | 3 expected assertion failures, no errors/skips; distinct from the passing contract |
| `python tools/run_rust_p2p.py --suite all`; `python tools/run_reference_p2p.py --suite all` | 40 passed each, including fixed/generated/replay/real heartbeat; identical case identities |
| Rust P2P `--suite generated --replay tests/p2p/fixtures/lifecycle.json` | 1 explicit replay passed |
| Rust P2P `--suite spoofing`, `--suite races`, `--suite regressions --user-cap 0` | 12, 10 and 1 passed respectively |
| Java P2P `--suite spoofing` | 12 expected assertion failures, no errors/skips |
| Rust P2P `--suite limits` with global/user caps `(0,-1)`, `(1,-1)`, `(2,-1)`, `(-1,1)`, `(-1,2)`, `(2,1)` | 3 passed per point, 18 total |
| Rust P2P `--suite rate --rate -1`, `0`, `1` | 2 passed per point, 6 total |
| `python tools/run_sessions.py --server rust` | 25 P2S memory/durable/restart checks passed |
| `python tools/run_sessions.py --server rust --mode p2p`, same with `--server java` | 12 passed each, including both new combined tests |
| Focused P2P session `-k test_login_lock` on Rust | 2 passed, 10 explicitly deselected; the later full 12-case run has no deselection |
| `python -m tests.support.p2p_process_audit --server rust` | SIGTERM reaps runner children, frees port and removes runtime; wrong-mode denial and external-process ownership checks pass |
| `python3 tools/verify_verus.py` | 196 verified, 0 errors, pinned macOS aarch64 verifier with `--no-cheating` |
| `python3 tools/check_lockout_mutations.py`; `python3 tools/check_p2p_mutations.py` | 14/14 and 14/14 compiled witnesses reach wrong behavior, named proof obligations reject it; production sources unchanged |
| Local Markdown paths/anchors and `git diff --check` | Pass |

Heartbeat observations: Rust closed the non-ponging peer with 1001 at 160.001s,
Java at 142.182s; both preserved a responsive signaling peer. Java's scheduler
phase differs; both satisfy the same cadence and aging assertions. The broader
Java cap/rate matrix and Java strict zero-cap/race suites were reviewed in source
and prior reports, not freshly rerun here. No prior counts are added to this table.

All passing JUnit selections report zero failures, errors and skips. The two
Java strict selections intentionally fail and are never included in passing totals.
Session/lockout lifecycle records have matched start/stop counts and expected
termination, including intentional SIGKILL cases. Wire runners report clean
shutdown; the process audit checks cancellation and external-process ownership.

Raw logs and runner JUnit/lifecycle metadata remain under this checkout's ignored
`reports/` tree. They are local artifacts, not promised files in a clean clone.
Initial failures are retained in `reports/review/initial-environment/`: missing
Hypothesis in the first selected venv, sandbox denial of loopback binding, online
package index resolution and the included-file formatting failure. Each required
selection was rerun after correcting its environment. The first lockout mutation
run detected the concurrent whitespace correction and is explicitly not counted;
its complete unchanged-source rerun is the 14/14 result above. The existing
Python 3.9 LibreSSL warning concerns these plain-loopback tests, not TLS evidence.

## Limits

Verus checks the actual synchronous production library bodies with the pinned
`--no-cheating` runner; it does not prove Axum/SQLx/Tokio, auth interleavings,
transport admission, codecs or network liveness. Unchanged P2S mutation families
were not rerun merely to repeat earlier expensive coverage; the whole proof
baseline and the two feature-related mutation families were checked.

No real WebRTC data channel, client clipboard encryption, TURN/NAT/STUN deployment,
TLS/proxy deployment, mobile E2E, production load or multi-process service was
validated. Clean/SIGKILL SQL restart tests do not prove physical power-loss
resilience. No main merge, push, release or package publication was performed.
