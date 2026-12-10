# Independent HTTP/P2P/documentation integration review

Review date: 2026-12-09, America/Argentina/Buenos_Aires. This is a local review
and test integration, not authorization to merge main, push or publish.

## Findings first

### P2 — unresolved baseline CI reliability: paused clock during SQLite I/O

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

This remains a CI-readiness issue. There is no hosted run of this unpushed review
branch; the passing protocol/proof and Java jobs of the base are not its validation.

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
of bugs. Merge readiness remains conditional on resolving or explicitly accepting
the identified baseline CI failure and validating the intended hosted revision.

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

Final results and source hashes are recorded in the compact review evidence
alongside this report. Raw logs and runner JUnit/lifecycle metadata remain under
this checkout's ignored `reports/` tree. They are local artifacts, not promised
files in a clean clone. Initial environment failures and the invalidated mutation
run are retained separately; they are not successful selections.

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
