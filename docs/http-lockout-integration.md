# HTTP login policy integration

Implementation base: `c125bd07c6eea9f64066316ed0cc29680ff4a2ef`.
Branch: `codex/http-lockout-integration`. This slice connects the existing verified
`lockout::Core` to HTTP; it does not implement the remainder of stage 3.

## Contract and authority

`POST /login` still accepts the first URL-encoded username/password fields,
normalizes the username with Java `String.trim`, requires the existing CSRF flow,
and responds with `302 /` on success or `302 /login?error` on policy/password
failure. Unknown, disabled, blocked and capacity-denied accounts do not obtain a
session. Storage/service errors retain the existing 500 response. Already valid
HTTP sessions and P2S connections are not revoked merely by a failed login or lock.

The existing auth owner now owns the policy and bounded username registry too.
Its `Attempt` command validates the canonical case-sensitive name, interns it,
records the attempt, and snapshots an enabled account/version only when the
policy allows verification. This also records permissible unknown and disabled
names. No password hashing precedes the attempt. Argon2 stays outside the owner
and retains the four-job semaphore; the command mailbox remains bounded at 128.

A verified result carries the immutable account snapshot, policy ticket and owner
identity. `Admit` first rechecks the current account ID, enabled state and credential
version. Only then may the one-use policy success transition reset history and
register a Core login / persist its session grant. No other owner command can run
between these steps, including while the owner awaits its local SQLite operation.
The owner never awaits client/network I/O or hashing. A failed durable grant insert
revokes the provisional login; the already consumed policy ticket/reset is not
rolled back on a storage error. No usable login/grant is returned on that error.
The existing middleware subsequently serializes
cookies; a revocation ordered after admission makes a late saved cookie invalid.

Later attempts (including policy denials), unlock, successful cleanup and prior
success invalidate old tickets. Rename/delete/password/status changes and user or
global logout make old account versions inadmissible **before** policy success,
so a stale successful verification cannot clear a current lock. A foreign user's
activity does not invalidate the ticket. Owner identity prevents mixing tickets
between instances. Durable session restoration uses its existing authorized grant
path; it is not a fresh password attempt and must not clear lockout state.

History is keyed by canonical username, not account ID: creation of a previously
unknown name does not erase its history. Rename leaves the old name's history for
normal cleanup and uses the new name's existing history, if any. Delete, account
mutation and logout do not erase policy history. These choices avoid using account
mutations as implicit unlocks; `/admin/unlock-user` is the explicit operation.

## Reference behavior and unlock wire contract

Unchanged Java source pin: `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
Unchanged release JAR: v3.5.1, SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
Source and artifact are independently pinned, not claimed reproducibly equivalent.
Inspected paths: `BruteForceProtectionService`, `UserPrincipal.isAccountNonLocked`,
`MyUserDetailsService`, `CustomAuthenticationSuccessHandler`, `SecurityConfiguration`,
`IpAddressResolver`, `ClipCascadeProperties` and the controller's unlock method.

The policy retains Java's unusual threshold semantics: the attempt reaching the
per-IP threshold is still allowed to verify, even though it establishes a lock;
a correct password on that attempt can succeed. The next attempt is blocked.
Exceeding the distinct-IP limit denies the triggering attempt. Deadlines are strict:
`now == deadline` remains locked. IP lock duration is
`base_seconds * (lock_count * scale)`, while a user-wide distinct-IP lock uses the
base duration. Success clears the distinct-IP set and the successful IP's history,
but preserves other IP histories. Unlock clears deadlines and invalidates callbacks,
while retaining counters, escalation counts and distinct-IP membership.

| `PUT /admin/unlock-user` request | Response |
| --- | --- |
| Anonymous | `302 /login` (Java may append servlet `;jsessionid` without a cookie) |
| Authenticated missing/invalid CSRF | `403`, no transition |
| Authenticated USER with CSRF | `400 Forbidden` |
| ADMIN, valid existing tracker | `200 User unlocked successfully` |
| ADMIN, invalid/missing/null/blank/untracked name | `400 Invalid user or operation failed` |
| Malformed JSON / container field | `400` |

The body is Java's `Map<String,String>` shape: scalar strings/numbers/booleans are
accepted as string values, absent/null becomes empty, containers are rejected.
Names are case-sensitive and not trimmed by this endpoint. A registered account
that has never attempted login has no tracker; unlocking it fails. A tracked
unknown or deleted name can be unlocked in Rust. An unlocked/empty tracker can
be unlocked repeatedly until cleanup removes it. Unlock does not revoke existing
sessions. Actor authority is rechecked inside the owner, serialized with revocation.

## Configuration and resource bounds

Protection is always enabled. All numeric values must be positive unsigned
integers, with the additional cap limits below. Invalid configuration fails startup
before binding or opening the database. Settings are fixed for a process lifetime;
there is no hot reload and no new dependency or database migration.

| Variable | Default | Meaning |
| --- | --- | --- |
| `CLIPCASCADE_MAX_UNIQUE_IP_ATTEMPTS` | `15` | Distinct IPs allowed before a user-wide lock |
| `CLIPCASCADE_MAX_ATTEMPTS_PER_IP` | `30` | Admitted attempts before establishing an IP lock |
| `CLIPCASCADE_LOCK_TIMEOUT_SECONDS` | `60` | Base lock duration |
| `CLIPCASCADE_LOCK_TIMEOUT_SCALING_FACTOR` | `2` | IP escalation multiplier |
| `CLIPCASCADE_LOCKOUT_MAX_USERS` | `4096` | Live username mappings/core users; maximum `65536` |
| `CLIPCASCADE_LOCKOUT_MAX_IPS` | `16384` | Global live `(username, IP)` records; maximum `262144` |
| `CLIPCASCADE_LOCKOUT_RETENTION_SECONDS` | `86400` | Idle retention before eligible history may be removed |
| `CLIPCASCADE_TRUSTED_PROXIES` | empty | Comma-separated exact IP literals, at most 64 |

The first four defaults match Java's corresponding `CC_*` properties. Java cache,
Ehcache disk persistence/eviction, snapshot exports and heap percentages are not
implemented or emulated.

Canonical usernames are bounded to 1024 UTF-8 bytes at login, registration,
bootstrap and rename validation. This is a resource-policy extension to Java;
preexisting externally imported oversized names are not supported by this profile.
Normalization still accepts Java-trimmable outer characters around a valid name.
The existing 64 KiB body bound is unchanged. The interner has at most `max_users`
entries and reusable slots; each live name has two bounded string copies, so
name contents alone consume at most `2 * max_users * 1024` bytes. Hash table/Vec
metadata, allocator capacity rounding and core user/IP records are additional,
bounded proportional storage, not an RSS guarantee. No hash of attacker names or
addresses is used as identity. Slot reuse cannot reuse an old ticket serial.

Every 20 seconds the existing owner maintenance tick visits at most 64 interner
slots (holes included), retaining a rotating cursor. Only a successful core cleanup
releases mappings: idle time must be **strictly greater** than retention and every
user/IP deadline must be expired. An active lock or capacity pressure cannot evict
protection. A table full of live histories denies new names/IP allocations; even a
correct password is denied. Cleanup scans bounded core tables per visited user,
so the work is bounded by the configured caps, not constant-time. Owner load/SQLite
latency may delay maintenance. These are policy-storage bounds, not a cap on all
HTTP connections, pending hash waiters, sessions or total application memory.

Time is monotonic process-relative seconds (`Instant::elapsed().as_secs()`). It
cannot wrap through wall-clock epoch conversion; core arithmetic saturates and
prevents rollback from shortening deadlines. A saturated deadline at `u64::MAX`
remains blocked until unlock. Unit/HTTP tests inject explicit policy time and use
hash-result barriers; production has no clock override or test HTTP endpoint.

## Trusted proxy algorithm

The production Axum service installs the real TCP `ConnectInfo<SocketAddr>`.
Missing connection metadata fails login extraction; no caller header supplies it.
By default the socket peer alone determines the key; `X-Forwarded-For`, `Forwarded`,
`X-Real-IP` and Java's other candidate headers cannot change it.

When the peer is explicitly listed in `CLIPCASCADE_TRUSTED_PROXIES`, accept exactly
one `X-Forwarded-For` field, at most 2048 bytes and 32 comma-separated IP literals.
Parse the entire field first. Empty/invalid/duplicate/oversized fields deny login with the ordinary error
redirect, preventing an alternate fallback lockout key. A missing field uses the
socket peer. Ports, CIDRs, hostnames, `unknown` and bracketed IPv6 are not
accepted. Starting at the peer, walk the list right to left while the current hop
is trusted; stop at the first untrusted hop. If every hop is trusted, use the
leftmost supplied address. `Forwarded` and other IP headers are always ignored.

Example: trusted proxies `127.0.0.1,192.0.2.254`, peer `127.0.0.1`, and
`X-Forwarded-For: 198.51.100.9,192.0.2.1,192.0.2.254` selects `192.0.2.1`, not the
spoofable left prefix. Trusted proxies must append the actual incoming peer (or
strip and regenerate the chain), and must be the only callers able to use those
trusted source addresses. Trusting a public client address is an operator error.

Keys are exact 128-bit IP values. IPv4 uses the IPv4-mapped IPv6 representation;
IPv4 and its `::ffff:` equivalent share a key. All other IPv6 values retain their
full identity, including IPv4-compatible IPv6. Text compression/casing does not
create aliases; unrelated IPv4 and IPv6 addresses cannot collide via truncation.

## Intentional differences and lifetime

Preserved core corrections include saturating arithmetic, explicit optional
deadlines, single-use latest-attempt tickets and safe cleanup/reuse. The earlier
[core report](lockout-core.md) records the late-success, overflow and missing-tracker
Java defects. This adapter adds strict HTTP regressions for untrusted forwarding,
unknown-name tracking across creation and capacity exhaustion. Those assertions
are separate from the shared contract and never skipped/xfail'ed for Java.

Unknown-name/disabled-name tracking, bounded idle cleanup, the username byte limit
and capacity-denial policy are explicit extensions. Rust does not reproduce Java's
unbounded tracker retention or unsafe forwarding-header trust. The adapter does
not weaken the existing core's stale-success protections to match Java callbacks.

Trackers and interners exist for one auth owner/process. Restart resets them in
**both memory and durable session modes**. Valid durable session grants may survive,
but lockouts do not persist. Each process has independent protection; shared-DB
multi-process service and distributed lockouts remain unsupported. This slice
makes no persistent-lockout promise.

## Validation

Validation was performed on 2026-12-09 in the isolated checkout. Shared network
checks create fresh disposable servers with identical policy values: attempts 2,
distinct IPs 2, base 2 seconds, scale 1. The permissions and multi-IP scenarios
use a 60-second base on both servers to isolate policy effects from expiry. The runner explicitly trusts its loopback
proxy only for the multi-IP fixture; Java's baseline forwarding behavior supplies
the same test identities. Each instance records actual settings, clean stop/crash
outcomes and profile changes. JAR checksums, Rust/lockfile identity, test selection
and JUnit completeness are checked. Tests contain no server-language branch,
database read or server implementation import.

The shared scenarios cover triggering correct passwords, blocked correct passwords,
success/reset, expiry, unlock permissions/CSRF/body/status, multiple IPs, unrelated
users and memory/durable restart behavior. Rust Tower HTTP tests cover exact expiry
and retention boundaries, saturated time, canonical IPs, spoofed/untrusted chains,
unknown-name history, user/IP capacity, controlled stale callbacks and live session
admission. Internal tests additionally cover config rejection, bounded cleanup,
slot/ticket reuse, cross-owner rejection and denial before hashing capacity.

The executable verified core and its specifications are unchanged; only its
obsolete introductory comment was corrected. Existing
Cargo core/model tests run as part of this task; no new proof claim is made for
Axum, SQLite, the interner, proxy trust, Tokio scheduling or the auth owner. The
existing Verus and mutation CI gates remain intact. New network suites are added
to the existing Rust and Java CI jobs, and included-file formatting is checked.

## Reproduction and retained results

```sh
cargo fmt --all -- --check
rustfmt --edition 2024 --check server/src/auth_lockout_tests.rs server/src/http_lockout_tests.rs
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
.venv/bin/python tools/run_lockout.py --server rust
.venv/bin/python tools/run_lockout.py --server java --jar /absolute/path/to/ClipCascade-Server-v3.5.1.jar
.venv/bin/python tools/run_lockout.py --server rust --suite regressions
# Expected strict failures on the pinned reference, not a passing CI gate:
.venv/bin/python tools/run_lockout.py --server java --suite regressions --jar /absolute/path/to/ClipCascade-Server-v3.5.1.jar
.venv/bin/python tools/run_rust.py --suite all
.venv/bin/python tools/run_rust.py --suite regressions
.venv/bin/python tools/run_sessions.py --server rust
python3 tools/check_lockout_mutations.py
```

The regression forwarding profile uses a distinct-IP limit of 15, so the third
spoofed address cannot accidentally pass the test by triggering Java's user-wide
lock. Regression durations are 60 seconds, avoiding short-expiry confounding.
Java is expected to fail all three regression assertions by accepting a login;
unknown-name tracking and bounded capacity are intentional extensions, while
untrusted forwarding is a trust-boundary correction. No reference assertion was
weakened or marked xfail. The initial shared unlock test incorrectly treated a
servlet `;jsessionid` path parameter as a different route; it was corrected to use
the same route comparison as the existing account-control contract tests.

Fresh results and retained local paths (under this checkout):

| Check | Result / evidence |
| --- | --- |
| Cargo formatting and included-file rustfmt | Pass |
| Strict Clippy, workspace/all targets/locked | Pass |
| Cargo workspace tests | 183 passed, zero failures/ignored; includes 137 binary tests |
| Shared lockout, Rust | 5 passed; `reports/lockout-rust-shared-zs0nfr2l/lockout.xml` |
| Shared lockout, Java | 5 passed; `reports/lockout-java-shared-20n8klmk/lockout.xml` |
| Lockout security regressions, Rust | 3 passed; `reports/lockout-rust-regressions-sw6l1mes/lockout.xml` |
| Lockout security regressions, Java | 3 expected strict failures on admitted login; `reports/lockout-java-regressions-1z3r0rrw/lockout.xml` |
| Full shared P2S/HTTP/generated/replay/harness suite | 477 passed, no skipped tests, clean server exit; `reports/rust-all-qvisuqex/rust.xml` |
| Existing HTTP/P2S security regressions | 18 passed; `reports/rust-regressions-aumkicq7/rust.xml` |
| Lockout negative controls | 14/14 compiled witnesses and named proof rejections; `reports/lockout-mutations-au_7spf3/summary.json` |
| Verus whole-library baseline | 196 verified, 0 errors; `reports/lockout-mutations-au_7spf3/baseline.log` |
| Memory/durable restart and crash suite | 25 passed; `reports/sessions-rust-tctjho_p/sessions.xml` |

The broad baseline run started before the final malformed trusted-proxy-header
rejection. Its default socket-peer path was unchanged; the final shared lockout
runs and focused HTTP check cover that tightening. Run metadata retains the
actual binary hashes and dirty working-tree status rather than presenting the
earlier binary as the final one.

All successful network runs require clean child-process teardown and complete
JUnit results. The sandbox initially prohibited loopback binding; the actual runs
above used approved local-network execution, not skipped tests. The first Python
environment lacked Hypothesis; the runs above used the repository's pinned test
dependency versions in a prepared environment. No dependency files changed.
The final malformed-proxy tightening also has a focused real-router test with a
correct password and a verified absence of a new session. The strengthened
cross-owner test creates matching active ticket tuples in two owners before
attempting a foreign admission; it passes without consuming the legitimate ticket. Core runtime/property
checks and HTTP concurrency barriers cover distinct evidence layers.

Integration overlap is limited to auth/config/http/main and internal test credential
construction. Any new `Credentials` constructor from the parallel P2P task must
supply its trusted `client_ip`; the constructor is internal, not wire-deserialized.
The main service now uses `into_make_service_with_connect_info::<SocketAddr>()`.
No neighboring implementation was merged into this checkout.

## Follow-up edits for the documentation task

This task intentionally leaves existing shared Markdown files untouched. Update:

- `README.md`, `server/README.md`: enabled login protection, settings, trusted
  proxy example, process-local lifetime and the new runner commands.
- `docs/http-auth.md`, `docs/compatibility.md`, `docs/structure.md`,
  `docs/testing-strategy.md`: the owner transition, unlock route, username bound,
  validation coverage and module boundaries described here.
- `docs/lockout-core.md`: supersede the standalone/not-connected status while
  retaining its historical proof/reference evidence and deliberate corrections.
- `docs/remaining-java-port.md`: mark only HTTP policy, trusted-IP integration and
  unlock complete. Account metadata, account caps, startup purge, signup/CAPTCHA
  and admin tracker snapshots/export remain separate tasks.

No P2P adapter integration, release, merge or push is part of this commit.
