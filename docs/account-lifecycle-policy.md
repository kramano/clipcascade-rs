# Account lifecycle policy

Implementation base: `d7c8b7b99428a7e5ec6daf71036feaa1ce6d4425`.
Contract selected before implementation, then refined against controller
transaction boundaries and disposable reference observations. Validation is below.

## Contract and reference trace

The pinned Java `FacadeUserService.registerUser` validates names, checks both
user and metadata repositories, counts `USER` through `UserService.countUsers`,
then writes metadata and credentials through separate repositories. The register,
password, status, rename and delete controller methods are transactional; this
does not serialize competing count/check/insert transactions. Bootstrap bypasses
the count. Source and release-JAR pins are independent; reproducible source-to-JAR
build provenance is not claimed. Startup is a `@PostConstruct` method also annotated transactional;
that annotation alone is not evidence of proxy-mediated startup atomicity.
`UserInfoService.registerNewUser` records epoch **seconds**, signup IP, null last
login/password change, zero failures and null lock duration. The success handler
removes the IP tracker and writes login details; password changes update their
timestamp; rename copies metadata; status changes do not change activity.
Nullable email/OTP/phone/names/notes are dormant fields, not implemented features.

Rust stores signup/login/password timestamps and signup/login IPs in nullable
columns on the stable account row. Existing rows migrate with unknown (NULL)
activity, never an invented signup time. Bootstrap has no request IP (NULL, rather
than Java's synthetic `0.0.0.0`). Successful
credential admission updates login details; cookie restoration, failed/stale
verification and ordinary authenticated traffic do not. Creation records the
resolved request IP (the administrator's IP for admin creation); unknown or invalid
proxy metadata remains NULL. Login still rejects malformed trusted proxy headers.
Password changes
update their timestamp atomically with credentials/version. Rename and status
preserve metadata. Failure counts and lock duration describe the successful
attempt's bounded IP tracker snapshot, not a lifetime account total; absent
history means zero. The last completed lock duration is stored as seconds rather
than Java's presentation string. No secrets or dormant OTP fields are exposed.

`CLIPCASCADE_MAX_USER_ACCOUNTS` defaults to `-1` (unlimited); zero denies all new
regular accounts; positive values count enabled and disabled USER rows. ADMIN is
excluded. Values below -1 and overflow are configuration errors (Java silently
denies creation for values below -1). Existing accounts above a lowered cap stay.
Creation uses the auth owner and a single SQL transaction: the authoritative
count, credential row and activity commit together. Failed operations consume no
quota. Accepted owner commands finish even if the HTTP waiter is cancelled.

Startup purge is disabled by default. `CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS`
opts in with an explicit nonnegative Unix epoch cutoff. Alternatively,
`CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS` defaults to `-1` (disabled); a
nonnegative value computes one cutoff from startup epoch seconds minus timeout.
Any negative timeout disables, matching Java. The two enabled settings are
mutually exclusive. Purge deletes USER rows with activity strictly before cutoff;
activity is positive last login, otherwise positive signup. NULL/zero/invalid
negative timestamps mean unknown; unknown age is retained. Disabled USER rows
are eligible. All ADMIN rows are excluded. Equal cutoff is retained. No addition
of timestamp and duration can overflow. Purge runs transactionally before the
registry/HTTP server starts; a failure aborts startup, not a partial purge.

Deleted and renamed-away names are immediately reusable, subject to the existing
Unicode uppercase uniqueness rule for live accounts. Metadata is tied to account
ID, not name. Deletion cascades durable grants; AUTOINCREMENT assigns recreated
accounts a fresh ID. Old cookies/grants cannot authorize the new account, before
or after restart. No deleted-name tombstone or reservation is persisted.
Name reuse does not clear
the existing username-keyed login lockout; administrator unlock remains explicit.

## Intentional corrections

Java's transactional count/check/insert does not enforce the quota against
concurrent creations (the pinned JAR admitted eight with cap one in the strict
probe). No claim of a reproduced partial credential/metadata commit is made.
Rust keeps both in one row and tests rollback explicitly. Java's purge
dereferences nullable signup and adds signed seconds without overflow protection.
Startup calls purge before removing deleted metadata. Rename/deletion
reserve names through UserInfo until startup, even after the credential account
has gone. Rust uses transactional rows and immediately frees names after durable
revocation. Unknown age cannot justify destructive deletion. Clean login with
missing tracker data cannot produce a negative failure count or lock duration.
Atomic quota and name reuse have strict shared black-box regressions. NULL-age
and arithmetic corrections are based on the source and independent invariants;
they have Rust store/property tests because no existing shared wire API can
install arbitrary historic metadata. The old post-deletion reservation assertion
is replaced by the stricter immediate-reuse and old-cookie-denial requirement;
live Unicode name uniqueness stays in the shared passing suite.

## Storage and limits

Forward migration `0003_account_activity.sql` extends SQLite without modifying
0001/0002 or Java reference/pins. One process per database remains required.
Session grants use epoch nanoseconds independently; activity uses epoch seconds.
No admin read API, signup/CAPTCHA, email/OTP/reset, PostgreSQL or multi-node support
is introduced. Existing Compose templates do not expose shorthand variables for
these settings; an operator can supply the `CLIPCASCADE_*` keys through a service
`environment` override. This stage does not claim new native-image validation.
Pure policy proofs do not establish SQL, async or crash correctness.

## Validation

All commands run from the isolated checkout on 2026-12-10. Runtime assertions
use HTTP/WebSocket only; store tests separately inspect SQLite. The Java JAR is
checksum-verified against the unchanged manifest. Each restart profile has its own
loopback port and disposable data; lifecycle records confirm expected teardown,
including deliberate SIGKILL cases. No production test endpoint was introduced.

| Command | Actual result |
| --- | --- |
| `cargo check --workspace --locked --offline` | Pass |
| `cargo fmt --all -- --check` | Pass |
| `rustfmt --edition 2024 --check server/src/*tests.rs server/src/auth_sessions.rs` | Pass, including included test files |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | Pass |
| `cargo test --workspace --locked --offline` | 199 passed; zero failures/ignored |
| `.venv/bin/python tools/run_account_lifecycle.py --server rust` | 8 passed |
| Same command with `--server java --jar PATH` | 8 passed |
| Lifecycle runner with `--server rust --suite regressions` | 3 passed |
| Same strict regressions with `--server java --jar PATH` | 3 failed as documented below; no xfail/skip |
| `.venv/bin/python tools/run_reference.py --http-only --jar PATH` | 122 passed; 177 non-HTTP cases explicitly deselected |
| `.venv/bin/python tools/run_rust.py --suite all` | 485 passed (299 contract/property/replay + 186 harness); zero failures/skips |
| `.venv/bin/python tools/run_rust.py --suite regressions` | 18 passed |
| `.venv/bin/python tools/run_rust_p2p.py --suite all` | 40 passed (fixed, generated/replay and heartbeat) |
| Same P2P runner with `--suite races` | 10 passed |
| `.venv/bin/python tools/run_sessions.py --server rust` | 25 passed |
| Same restart runner with `--mode p2p` | 12 passed |
| `.venv/bin/python tools/run_lockout.py --server rust` | 5 passed |
| Same lockout runner with `--suite regressions` | 3 passed |
| `.venv/bin/python tools/check_http_lifecycle.py` | 6 real-process cases passed |
| `python3 tools/check_account_policy_mutations.py` | Whole-library Verus baseline: 198 verified, 0 errors; 3/3 compiled negative witnesses rejected at their named obligations |

The new mutation runner invokes `tools/verify_verus.py` on the production library,
then compiles isolated mutant copies and rejects quota equality, cutoff equality
and admin deletion. The server calls these exact `account_policy.rs` bodies.
No SQL or async operation is claimed to be verified by Verus.

The strict reference run admitted all eight concurrent creations at cap one and
returned 400 for each freed-name reuse (delete and rename). These remain failing
requirements on Java. The initial P2S all run had 484 passes and one old assertion
requiring deleted-name reservation; the final suite replaces that obsolete
requirement with the separately executed strict reuse/replay tests. Assertions
about successful deletion, live-name uniqueness and session revocation remain.
An intermediate Verus-incompatible `if let` chain was replaced by `match`; the
proof and strict Clippy both pass on the final body. Earlier environment setup
failures (missing Hypothesis and sandbox-denied loopback binds) occurred before
valid network observations and are not counted as results.

CI runs the new shared suite for Rust and Java, the strict integrity suite for
Rust, and the three proof mutations in the existing Check workflow. It does not
add another complete Check workflow. Detailed commands, source/binary hashes,
JUnit counts, raw-report locations and teardown summaries are retained in
[validation evidence](account-lifecycle-validation.json). Tests ran on the
implementation working tree before commit; its source hashes, rather than the
base HEAD printed by runners, identify the implementation tested.

Remaining limitations are deliberate: one SQLite process, no physical power-loss
claim, no public metadata read surface, and no new container-image or real-client
WebRTC evidence. No requested lifecycle requirement remains intentionally skipped.
