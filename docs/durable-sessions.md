# Durable HTTP sessions and restart recovery

Stage 2 implementation was based on `0bf1503e801264490c90752c806a11d1f704218f`
and delivered in `e70b84b5c2a1de08bae3033865fae0000e4011fc`. It is integrated at
the audited revision `c125bd07c6eea9f64066316ed0cc29680ff4a2ef`; see the
[completed-task review](completed-tasks-review.md) for subsequent test corrections
and integrated results. Counts below retain their original branch provenance.

## Configuration and storage

`CLIPCASCADE_SESSION_PERSISTENCE_ENABLED=true` opts into SQLite sessions. The
boolean defaults to `false`; Moka remains the memory store. Cookie name,
HttpOnly/SameSite/browser-session behavior, CSRF, inactivity TTL and the P2S
protocol remain unchanged. `CLIPCASCADE_SESSION_TTL_SECONDS` applies to both
stores. Run one application process per database; this is not clustering.

Migration `0002_sessions.sql` adds the library's `tower_sessions` schema and
`session_grants`. Migration 0001 is unchanged. Opening a memory-mode process
transactionally clears both tables before serving requests, so a durable ->
memory -> durable transition cannot recover old credentials. Users, IDs,
passwords and bootstrap behavior are preserved. SQLite connections explicitly
use `synchronous=FULL`. Storage must still honor SQLite's synchronization calls;
process SIGKILL checks do not establish physical power-loss guarantees.

The evaluated and pinned `tower-sessions-sqlx-store=0.16.0` uses
`tower-sessions-core ^0.15.0` and `sqlx ^0.9.0`, resolving to this project's
0.15.0 and 0.9.1. It supplies create/collision handling, save/load/delete and
expired-record deletion. SQLx's `time` feature and MessagePack dependencies are
added to the lockfile; no PostgreSQL backend is implemented.

There is one necessary serialization adapter in `sessions.rs`. The project's
`serde_json/arbitrary_precision` feature causes MessagePack to decode ordinary
JSON numbers as arrays of strings (an auth-hash byte `36` becomes `["36"]`).
The wrapper encodes the data map as a JSON string inside the library Record,
then decodes it on load. It retains exact JSON numbers without changing legacy
message parsing or forking the session library. A component test exercises
actual SQL storage with auth-hash bytes, an integer above u64 and a long decimal.
Invalid MessagePack/envelopes/auth/CSRF data are invalid sessions and redirect
normally; database errors remain errors and never select a cached principal.

Migration 0003 adds [account activity](account-lifecycle-policy.md). Startup purge
is opt-in and deletes users plus their grants in one transaction before registry
loading. Recreating a name assigns a new ID; neither stale records nor old grants
can bind to it. Credential admission commits last-login metadata and its grant
atomically; restoring a cookie does not refresh last-login metadata.

## Authorization and linearization

The cookie identifies a library HTTP record. Its axum-login user ID is a random
128-bit grant token, not a Core index. A durable grant contains the stable account
ID, credential version and inactivity deadline in epoch nanoseconds. It contains no Core login IDs,
auth events, connection generations or trusted serialized roles/names.

`Backend` retains the existing bounded FIFO owner. Password verification happens
outside it, followed by current account/version admission inside it. HTTP session
restoration validates the grant against the current SQLite account, enabled flag,
version and deadline, then the owner's registry. An admitted grant receives a
fresh process-local Core binding, reused only inside that process. A restart test
occupies the former user's index with another account before recovery and checks
that the recovered identity still belongs to the original account.

| Operation | Durable linearization point | Local result before reply |
| --- | --- | --- |
| Fresh login | Insert grant after current-version check | Register binding; no token returned if insert fails |
| Restore | Conditional grant renewal with current account/version/expiry | Reuse or create the correct binding |
| POST logout | Delete the exact grant | Revoke that login and its sockets |
| User/self logout | Increment that account's credential version | Revoke every login for the account |
| Global logout | One transaction increments all versions and deletes HTTP records | Revoke all logins/sockets, including caller |
| Password/name/enabled mutation | One account UPDATE including version bump | Revoke target and install replacement account |
| Delete | DELETE account; foreign-key grant cascade | Revoke target and remove account |

User/global logout also invalidates a password verification begun before logout.
A subsequent fresh verification can log in normally. Permission/CSRF/invalid-input
checks still precede mutation. A failed SQL mutation is not acknowledged and does
not partially change the registry. The owner completes an admitted command even
if its request/reply receiver is cancelled. Production has no await between a
successful mutation commit and its local revocation/update.

Middleware saves after the handler returns and can race revocation. Those writes
only store HTTP data; they cannot issue a grant or change its version. Even a
library upsert recreating a deleted HTTP row with old auth data is unauthorized
after logout, including after restart. A middleware-save error replaces a
successful handler response with a server error. Cancelling a save can leave a
record missing or stale, but cannot restore a revoked grant. Global logout also deletes anonymous HTTP/CSRF records in the same transaction.
A concurrent anonymous save may recreate anonymous data, but confers no authority.

HTTP accesses renew inactivity; WebSocket traffic does not. The owner checks
process-local monotonic deadlines at existing admission boundaries. Durable
recovery additionally uses wall-clock deadlines; a sane system clock is an
operational prerequisite, as for the library store. Every 60 seconds the owner
runs library expiry deletion and removes expired/stale-version grants. Cleanup
errors are logged and retried on the next sweep; every lookup still checks expiry.
An expired local binding is durably revoked before renewal; if SQL I/O crosses
its deadline, the renewed grant is deleted before returning an invalid session.
Controlled monotonic-clock tests cover both sides of this boundary and then reopen
the database to ensure expiry cannot revive the grant.
Core history has the same process-lifetime retention limitation as the baseline.

## Reference and shared restart harness

Source pin: `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
Release: v3.5.1, artifact SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
`reference/java/manifest.json` is required and verified. Source and JAR are
independently pinned; no reproducible source-to-artifact claim is made.

Reviewed Java paths: `SessionPersistenceConfiguration`, `SessionService`,
`SecurityConfiguration` (SpringSessionBackedSessionRegistry and logout handlers),
and the actual account mutation paths in `FacadeUserService`. The reference uses
Spring JDBC session records and deletes them during explicit revocation; Rust
uses independent stable/versioned grants, not Java serialization or schema.

`tools/restart_server.py` preserves a private data directory and localhost endpoint
while replacing the process. `tools/run_sessions.py` supplies it as a pytest
fixture to `tests/sessions`. Shared assertions only use HTTP/WebSocket and the
opaque restart operation: no database reads, server imports, language branches,
skips or xfails. Each case has its own database, endpoint and accounts. Planned
SIGKILL is recorded separately from unclean teardown; unexpected death or forced
kill during normal shutdown fails. Lifecycle metadata records each profile/TTL
transition, storage settings and process outcome. Run metadata records source,
artifact/binary checksum, compiler/runtime, lockfile and exact selection.

```sh
.venv/bin/python tools/run_sessions.py --server rust
.venv/bin/python tools/run_sessions.py --server java --jar /absolute/path/to/ClipCascade-Server-v3.5.1.jar
# Reproduce the reference's delayed-flush defaults explicitly:
.venv/bin/python tools/run_sessions.py --server java --jar /absolute/path/to/ClipCascade-Server-v3.5.1.jar --java-write-delay-ms 500
```

The durable Java launch sets `CC_SESSION_PERSISTENCE_ENABLED=true` and H2
`WRITE_DELAY=0` on every start, while retaining the reference's encrypted file
configuration. H2 otherwise defaults to a 500ms delay between commit and log
flush ([H2 command documentation](https://www.h2database.com/html/commands.html#set_write_delay)).
This is a named deployment setting, not a reference patch or relaxed assertion.
Default-H2 crash failures and the explicit-durability results are recorded below.
The shared expiry case uses 60 seconds to cover the servlet timeout granularity;
controlled Rust components test expiry/cleanup without waiting for wall time.

## Component evidence and limits

New tests cover malformed/missing HTTP records, corrupt auth/CSRF fields,
database failures in grant restore/revoke and middleware load/save, expiry and
cleanup, migration from only version 0001, stable identity despite reused Core
indices, and memory-token rejection in a new process. SQL writer locks and FIFO
barriers exercise cancellation. A test-only commit gate pauses the actual
production mutation function immediately after SQL commit; aborting the owner
before local revocation/reply then reopening SQLite proves recovery rejects the
old grant for current/user/global logout, password/name/status changes and delete.
These are controlled schedules, not sleeps offered as race evidence.

The shared suite additionally uses actual clean termination and SIGKILL, reuses
the same cookie, reconnects P2S, checks all nine HTTP mutation routes and scope,
CSRF, invalid cookies, expiry and persistence disable/re-enable. It is not an
exhaustive scheduler exploration or a power-cut/filesystem durability test.

No synchronous Core body or specification changes. Existing registration,
revocation, socket ownership and transport admission proofs apply to the same
functions. SQL, serialization, request cancellation and asynchronous durability
are tested here; they are not claimed as Verus proofs.

## Integrated boundary and P2P recovery

Migration 0002, storage dependencies, auth/session modules, config/router hooks
and tests are integrated together. Migration 0001 and the Java pins are unchanged.
The [workflow](../.github/workflows/check.yml) invokes the separate Rust and Java
session runners; their base P2S runners still default to memory sessions.

HTTP session recovery does not restore an open WebSocket, a queued delivery or a
client WebRTC channel. The shared tests explicitly reconnect P2S with the recovered
cookie. `run_sessions.py --mode p2p` separately checks fresh peer UUIDs and
revocation after recovery; see the [integration review](http-p2p-docs-review.md).

The P2P adapter reserves a socket through the same auth owner before upgrade.
Both endpoint generations and authorization deadlines are checked before writer
admission. Recovered grants obtain fresh process-local bindings; login indices
are never persisted as authority. All revoke paths affect both network modes.
Lockout trackers reset on process restart in both session modes; retained grants
do not reset history during ordinary restoration. No live WebRTC channel is restored.

## Historical branch validation

These commands were executed during the stage-2 branch work, not rerun by the
documentation audit. The base revision's CI was not reused.

Validation on 2026-12-09 (macOS aarch64, Rust 1.100.0):

- `cargo fetch --locked` completed before offline proof work.
- `cargo fmt --all -- --check` and
  `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.
- `cargo test --workspace --locked`: 158 tests passed, none failed/ignored
  (2 library, 124 binary/component, 32 external Rust tests);
  `reports/durable-cargo-tests-final.log`.
- `.venv/bin/python tools/verify_verus.py`: 151 verified, 0 errors;
  `reports/durable-verus.log`. The pinned verifier was installed into this
  worktree's `target/verus`; no synchronous proof target changed.
- `.venv/bin/python -m pytest tests/harness -q`: 152 passed; `reports/durable-harness-final.log` (includes eight new
  restart-runner checks).
- `.venv/bin/python tools/check_http_lifecycle.py`: 6 passed.
- `.venv/bin/python tools/run_rust.py --suite regressions`: 18 passed;
  `reports/rust-regressions-xzeux1xc/rust.xml`.

The initial Java run using the default H2 flush delay produced **17 passed,
8 failed** in `reports/sessions-java-_5dmwa48/sessions.xml`. Every failure was
an acknowledged revocation followed immediately by SIGKILL: current/self/user/
global logout, admin password change, rename, disable and delete. The old cookie
returned HTTP 200 with its old identity after restart instead of redirecting.
The self-password timing happened to pass in that run; this does not establish
that route is crash-safe with delayed flush. The retained default-setting failures
are not skipped/xfail or copied into Rust behavior. The focused H2 `WRITE_DELAY=0`
self-logout rerun passed (`reports/sessions-java-m0nuhypg/sessions.xml`).

The first memory `all` run caught missing principal-registry cleanup when the new
opaque-token lookup observed an invalid cookie. This was corrected to preserve
the previous response semantics. That outdated run was deliberately stopped,
with normal server teardown, before rerunning the full suite; it is not counted
as a successful run.


- Full Rust restart/session suite: **25 passed**, no skips or failures;
  `reports/sessions-rust-62jf6uyn/sessions.xml`. After the final local-expiry
  guard, all 14 durable auth component tests were rerun, plus the same-cookie
  clean/crash reconnect and inactivity network scenarios: **3 passed**,
  `reports/sessions-rust-dzyu_d_8/sessions.xml`.
- Full Java restart/session suite with explicitly configured H2
  `WRITE_DELAY=0`: **25 passed**, no skips or failures;
  `reports/sessions-java-gklcjfx0/sessions.xml` and `run.json`. This validates
  the configured durable profile, not Java's delayed-flush defaults.

The Python environment is private to this worktree. System Python 3.9.6 emits
an existing urllib3/LibreSSL compatibility warning; it was not suppressed. All
server tests above use disposable localhost HTTP, not HTTPS. No other Python
environment or another chat's Cargo target directory was changed.


One intervening harness run failed the unchanged benchmark CPU-sampling test:
it obtained 0.0155 CPU seconds in its 0.15-second wall window, below its required
0.02 CPU seconds, during concurrent server/test activity. After the Java and
Cargo runs finished, the unchanged complete harness passed 152/152 in 1.01s.
The failed run remains in `reports/durable-harness.log`; no assertion was relaxed.


The corrected full memory/P2S run completed: **450 passed**, no failures/skips,
with clean server exit 0; `reports/rust-all-doy2mxuz/rust.xml` and
`rust-server.json`. Command: `.venv/bin/python tools/run_rust.py --suite all`.
It includes all HTTP/legacy/extended cases, replay and 48 generated examples
(local budget: four per each of 12 properties). The subsequently added eighth
restart-harness test is also covered by the separate 152/152 harness run.

Production-file hashes for the reviewed working tree are retained in
`reports/durable-source-hashes.json`. The network run metadata identifies the
base commit plus dirty working tree and its actual binary hash; it does not
mislabel these results as measurements of the untouched base.
