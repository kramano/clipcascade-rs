# Account session controls (stage 1)

Profile: `p2s-memory-sessions`. Source pin:
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; independently pinned release JAR:
`v3.5.1`, SHA-256 `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.

Subsequent [integration review](parallel-integration-review.md) fixed a test-only
TCP-reset handling issue and exposed a cold-start pre-CONNECT race in Java.
The validation counts below are branch-local historical results, not evidence
that every Java scheduling interleaving satisfies revocation.

## Explicit logout routes

- `DELETE /logout-session`: revoke every login of the caller.
- `DELETE /admin/logout-user-session`, JSON `username`: revoke every login of
  that account. The singular spelling does not select an individual session.
- `DELETE /admin/logout-all-sessions`: revoke every account, including the caller.
- Existing `POST /logout` still revokes only the current login.

The owner rechecks authorization and executes existing account/network revocation
before replying. Cookies, connected sockets and sockets awaiting CONNECT lose
access. New authentication remains possible. No Core/proof bodies changed.

Admin logout denial is `403 Forbidden`; malformed/unknown usernames are `400`.
Success bodies match SessionService. In memory mode a principal can remain after
revocation until its HTTP session observes expiration; repeated logout then still
reports that principal. After HTTP invalidation or ordinary logout, the last
principal disappears and the response reports no active sessions. This is response
bookkeeping only; Core validity is the authorization boundary.

The new scenarios live in `tests/contract/test_account_session_controls.py` and
use the same HTTP/WebSocket client for Java and Rust. They cover permissions,
CSRF, all login scopes, unrelated users, caller revocation, repeated requests,
empty/unknown users, pre-CONNECT sockets and fresh login. A controlled auth test
checks that the response cannot precede revocation and that stale actors cannot
revoke again. Existing P2S suites remain part of the validation gate.

### First slice validation (2026-12-09)

The focused module passed **26/26 on Java and Rust**, no skips:
`reports/java-5yhm5c6f/java.xml`, `reports/rust-all-2wxtnfbg/rust.xml`.
Both disposable servers shut down cleanly. The temporary
`/private/tmp/account-session-focus.py` wrapper changed only pytest selection in
existing runners (`--suite all`); report counts describe the focused module, not
the full suite. The initial full runs exposed test-only probe/redirect mistakes;
those runs are not passing evidence. Full-suite validation is recorded below.

The baseline workspace unit run passed 125 tests; the subsequently added
`explicit_logout_scopes_revoke_before_reply_and_preserve_other_accounts` test also
passed. `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.

## Durable name and status mutations

| Route | JSON fields | Success response |
| --- | --- | --- |
| `PUT /admin/update-username` | `oldUsername`, `newUsername` | `Username updated successfully` |
| `PUT /admin/toggle-user-status` | `username`, `enabled` | `User enabled successfully` / `User disabled successfully` |

Both require ADMIN and CSRF. Authenticated USER requests get `400 Forbidden`.
They can target the administrator itself, including disabling the last admin,
as in Java. A successful self-operation revokes the requesting login too.
The destructive self-admin scenario is isolated from the ordinary contract suite.

`toggle-user-status` sets a value; it is not an inversion operation. JSON boolean
true or a string equal to `true`, ignoring ASCII case, enables the account.
Missing/null/other scalar values mean false, as with Java Boolean.parseBoolean.
All map values must be scalars or null, even unknown fields; arrays and objects
are rejected. Numeric and boolean scalar fields use Java's Map<String,String>
conversion. Login and existing target lookup use exact case. New names use the
existing uppercase reservation rule, so same-name, case-only, Unicode-equivalent
uppercase and other-account collisions are rejected. The later
[account lifecycle policy](account-lifecycle-policy.md) frees renamed-away
and deleted names immediately after commit. Metadata follows the stable account ID;
a reused name never inherits the old account or its sessions.

The auth owner checks the current actor, target and name reservation, then commits
one SQLite UPDATE of username/enabled/credential_version, qualified by stable ID
and the expected version. It rejects a zero-row update. On failure neither registry
nor revocation changes. On success it invokes the existing account revocation path,
updates its registry and replies without an intervening await. Cancelled receivers
cannot cancel an accepted mutation. An already verified password carries the old
version and cannot gain admission after rename, disable, disable-then-enable, or
repeated enable. Already admitted transport bytes cannot be recalled; queued bytes
must acquire current authorization and revoked sockets close without network progress.

No schema migration was needed: the original `0001_users.sql` already contains
stable autoincrement ID, enabled and credential_version. That migration and its
checksum are unchanged. Tests reopen a populated database without bootstrap,
mutate accounts, restart again, and check ID/version/status/name and login behavior.
HTTP sessions remain in memory and do not survive restart.

Official clients derive encryption keys using the username. In the pinned desktop
source, `ClipCascade_Desktop/src/utils/cipher_manager.py::hash_password` includes
`username + password + salt` in PBKDF2 salt. Renaming therefore changes newly derived
keys even with the same password; clients need consistent names/settings and fresh
login. This server does not migrate encrypted content or client key storage.

## Controlled tests and reference deviations

`server/src/account_session_tests.rs` runs against the real backend/owner and
SQLite. It covers verify-before-mutate/admit-after-mutate, disable/enable ABA,
multiple logins, pre-CONNECT sockets, stable IDs, restart durability, stale actors,
self-admin changes, cancellation and invalid names. An AFTER UPDATE trigger raising
ABORT proves statement rollback leaves durable values, registry and access intact.
The ordering comes from explicit owner commands and acknowledgments, not sleeps.

`server/src/delivery_account_session_tests.rs` uses the existing controlled Sink
and production writer. It parks the writer in poll_ready, performs each logout/
rename/status operation, releases backpressure after acknowledgment and asserts no
start_send for stale delivery. Separate tests consume previously issued admission
tickets after rename/disable/repeated-enable and assert rejection.

The correctness regressions are separate from the shared compatibility suite:

| Input | Pinned Java observation | Rust invariant/response |
| --- | --- | --- |
| Rename absent or wrong-case old name | 500 error | Expected invalid input is 400 `Invalid user or username`; no account/access change |
| Rename with edge TAB, NUL or CR | 200; login later trims the new name | Reject unaddressable names with 400; preserve original account/access |
| Admin logout using wrong case | 200 `No active sessions found...` while the actual user remains logged in | Exact-name lookup returns 400 `User not found`; no false success |

All six tests in `tests/regressions/test_account_session_controls.py` fail on the
pinned Java JAR with these observations (`reports/java-lqt36sfd/java.xml`), with no
skips/xfails, and pass on Rust as part of its regression suite. Java source and JAR
were not modified. The existing stronger name validation is extended to rename.

## Running and integration boundaries

Normal full validation from this worktree:

```sh
cargo test --workspace --locked
cargo fmt --all -- --check
rustfmt --edition 2024 --check server/src/account_session_tests.rs server/src/delivery_account_session_tests.rs
cargo clippy --workspace --all-targets --locked -- -D warnings
/Users/max/projects/rust-clip-cascade/.venv/bin/python tools/run_rust.py --suite all
/Users/max/projects/rust-clip-cascade/.venv/bin/python tools/run_reference.py --jar /Users/max/projects/rust-clip-cascade/reference/java/artifacts/ClipCascade-Server-v3.5.1.jar --suite all
/Users/max/projects/rust-clip-cascade/.venv/bin/python tools/run_rust.py --suite regressions
```

Focused checks use the unchanged runners with the temporary
`/private/tmp/account-session-focus.py` selection wrapper. It replaces the pytest
paths only; `ACCOUNT_TEST_SELECTION` defaults to the new contract module. Set it to
`tests/destructive/test_account_self_controls.py` for the isolated self-admin check,
or `tests/regressions/test_account_session_controls.py` for reference-defect evidence.
Do not mistake the wrapper's `--suite all` launch metadata for a full-suite selection:
its JUnit report contains only the selected file. Against a separately launched
**disposable** server these same files can be selected directly:

```sh
python -m pytest tests/contract/test_account_session_controls.py --base-url "$DISPOSABLE_BASE_URL"
# Run alone; disables the only admin and leaves no privileged cleanup session.
python -m pytest tests/destructive/test_account_self_controls.py --base-url "$DISPOSABLE_BASE_URL"
```

Supply `CC_TEST_ADMIN_PASSWORD` and, if necessary, `--admin-user`. No shared Python
environment was changed. The available Python 3.9 environment emits an existing
urllib3/LibreSSL warning; it does not affect these loopback HTTP checks.

Production changes are in `server/src/auth.rs` and `server/src/http.rs`. The only
`delivery.rs` change is one test include. New tests/docs have unique paths. No
changes to shared fixtures, client helpers, runners, requirements, dependency pins,
Core/proof bodies, migration files, README or the common plan. Future integration
must reconcile auth command/registry and HTTP route additions; retain both test
includes if another branch extends delivery tests. Verus was not rerun because no
verified executable body or proof contract changed. The existing core revocation
paths are reused; these tests establish async/storage behavior separately.

Persistent sessions, brute-force unlock, P2P, signup, read APIs, dashboard and
client/mobile end-to-end encryption testing are outside this implementation.

## Validation record (2026-12-09)

Base: `e539ee10ecb5c6b1ad545a780bfebeccdbec21b8`; branch:
`codex/account-session-controls`. First slice commit: `97704c8`.
Runs used this branch's working tree; runner metadata correctly records the
then-current parent commit plus `working_tree_dirty: true`, not a clean parent build.

| Check | Actual result | Evidence |
| --- | --- | --- |
| `cargo test --workspace --locked` | 134 passed (2 + 108 + 4 + 13 + 7), no ignored tests | `/private/tmp/account-session-unit-final2.log` |
| `cargo fmt --all -- --check` and explicit rustfmt for the two include files | Passed | Final formatting check |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Passed, no warnings | `/private/tmp/account-session-clippy-last.log` |
| Final new contract module, Java | 82 passed, 0 failures/errors/skips | `reports/java-qpqm07dk/java.xml` |
| Final new contract module, Rust | 82 passed, 0 failures/errors/skips | `reports/rust-all-qenlsj07/rust.xml` |
| Isolated self-admin rename/repeated-enable/disable | 1 passed each | `reports/java-9qjxudpa/java.xml`, `reports/rust-all-cqimvxcf/rust.xml` |
| Strengthened global logout, including admin WebSocket | 1 passed each | `reports/java-rdpz29e2/java.xml`, `reports/rust-all-o3fjb6d1/rust.xml` |
| `tools/run_rust.py --suite regressions` | 16 passed, including all 6 account regressions | `reports/rust-regressions-el_zoeuw/rust.xml` |
| Account correctness regressions on Java | 6 expected failures, not hidden with xfail/skip | `reports/java-lqt36sfd/java.xml` |

All listed disposable server runs report clean shutdown. The final focused module
includes the scalar-map/container validation refinement after the broad runs were
launched. The subsequent global-logout test enhancement was rerun on both servers.
A final targeted auth test retains the pre-CONNECT queue receiver until revocation,
so receiver teardown cannot accidentally satisfy its closure assertion.


The complete shared contract plus harness passed **356/356 on each server**,
without failures/errors/skips:

- Java: `reports/java-whz79cr_/java.xml`, 534.04 seconds.
- Rust: `reports/rust-all-k2vvgy5_/rust.xml`, 574.25 seconds.

These broad runs include the existing HTTP, legacy STOMP/JSON, extended
capabilities/discovery/targeted JSON/CCB1 and harness suites. They were launched
before the final scalar-map refinement and the three corresponding malformed-map
cases; all 82 new scenarios were subsequently checked on the final implementation
as recorded above. The global-admin WebSocket enhancement and retained-queue auth
barrier each passed their final targeted rerun. Both broad-run metadata files
report `pytest_exit_code: 0` and `shutdown_clean: true`. No performance conclusion
is drawn from elapsed times under concurrent test load.

The final auth barrier command was:
`cargo test --workspace --locked verified_password_cannot_cross_rename_or_disable_enable_barrier`
(1 passed; other cases explicitly filtered), with evidence in
`/private/tmp/account-session-barrier-final.log`. This is additional evidence,
not a substitute for the 134-test workspace run.
