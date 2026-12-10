# Remaining Java feature port

Current-state audit: **2026-12-09**, Rust
`c125bd07c6eea9f64066316ed0cc29680ff4a2ef`. Java source remains
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; the release JAR is independently pinned
in [the manifest](../reference/java/manifest.json). The original gap inventory at
`ef8e1d0` is historical and available in Git history. The table below replaces it;
completed stages are not instructions to implement the same work again.

The objective is client-visible coverage with independent Rust internals. Java
is evidence of observable behavior, not an unconditional correctness oracle:
confirmed defects require explicit deviations and regressions. Plans below are
not implemented features or authorization to start every stage. See the
[audit](documentation-audit.md) for sources and conditions for the next refresh.

## Current coverage and remaining backlog

Checked against the [Rust router](../server/src/http.rs),
[configuration](../server/src/config.rs), [package](../server/Cargo.toml),
[completed-task review](completed-tasks-review.md), and the pinned
[Java API](../reference/java/upstream/ClipCascade_Server/API.md) and
[controller](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/controller/ClipCascadeController.java).
Endpoint presence alone does not establish equivalent behavior.

| Area / original stage | Implemented at the audited revision | Remaining work |
| --- | --- | --- |
| P2S transport | HTTP auth, STOMP 1.0/1.1/1.2, legacy/targeted JSON, CCB1, discovery and revocation | Preserve coverage; broaden configuration/deployment boundaries (8) |
| Shared generated harness (0) | Bounded Hypothesis wire/lifecycle cases, independent oracle and portable JSON replay | General rule-based state machine and malformed-wire fuzzing |
| Account mutations (1) | Register/delete, own/admin password changes, explicit user/global logout, rename and enable/disable | No implementation remaining in the defined mutation slice; admin read/metadata APIs are stage 6 |
| HTTP sessions (2) | Memory default; opt-in SQLite records/grants, durable revocation and clean/SIGKILL restart tests | Single-process SQLite slice complete; power-loss/storage guarantees are not established; PostgreSQL optional |
| Login/account policy (3) | Password verification, disabled-account denial, bounded hashing, standalone verified lockout core | HTTP/trusted-IP enforcement and unlock route; account cap, activity metadata and inactive-account purge |
| Public signup (4) | Absent | Signup/CAPTCHA/registration flow, disabled by default |
| P2P (5) | Independent verified peer/routing/quota core; Java wire contract, generated/replay/heartbeat and limit runners | Rust WebSocket/auth adapter, live P2P mode, timer/writer integration and real-client transfer |
| Admin read APIs (6) | Absent | User lists/details, online users, tracker snapshots, pagination, statistics/time |
| Browser application (7) | Minimal login/logout/home pages | Operational home/admin UI, supporting metadata/help routes |
| Operator options (8) | SQLite, bind/origin/cookie/TTL, persistence toggle and integer MiB settings | Exact byte-size option, tested TLS/proxy deployment, logging; optional PostgreSQL/external broker |
| Client/deployment evidence (9) | Dated desktop P2S experiment and specific benchmarks | New-mode desktop/mobile, WebRTC transfer, proxy and wider load checks |

Memory is the default session mode. HTTP recovery creates fresh process-local
login bindings; clients must reconnect WebSockets. Neither live WebSockets nor
WebRTC channels are restored. Process crashes are not physical power-loss tests.

Rust's `/server-mode` still returns P2S and `/stun-url` an empty URL. There is no
Rust `/p2psignaling` route or HTTP lockout enforcement at this revision. Java-only
signaling results are not Rust network results. PostgreSQL and an external STOMP
broker are optional deployment choices, not v1 blockers. A Java external-broker
option does not establish multi-node application correctness: peers, revocation
and account state require coordination of their own. Rust supports one process.

## Remaining delivery order

Preserve the working P2S/profile gates while integrating HTTP lockout and P2P
adapters as separate slices. Stages 1 and 2 are complete in their defined scope.
Stage 6 depends on account metadata/tracker work from stage 3; stage 7 consumes
those APIs. Original stage numbers are retained for existing references.

### 0. Extend the shared test harness as features arrive

The current [runner/profile table](testing-strategy.md#runners-and-profiles)
distinguishes three launch paths: `run_rust.py`/`run_reference.py` retain the
`p2s-memory-sessions` default; `run_sessions.py` configures restartable Rust/Java
durable sessions; `run_reference_p2p.py` configures Java P2P or checks an already
configured external endpoint. A profile label alone does not configure a server.
Signup and external-broker profiles remain future work. Unknown profiles fail.

Bounded Hypothesis wire/lifecycle scenarios, per-example isolation and versioned
sanitized JSON replay already exist; see [protocol properties](protocol-properties.md).
Extend them to a broader independent state machine and malformed-wire inputs.
Keep the same assertions for both languages, explicit known-defect regressions,
no server/database imports, isolated accounts/transports per example and shrink,
and bounded deadlines. A seed or action replay does not reproduce OS scheduling.

### 1. Account and session mutations — completed scope

The three explicit logout routes, enable/disable and rename are implemented with
permission/CSRF checks, stable account IDs and serialized revocation; see
[account controls](account-session-controls.md). `POST /logout` revokes one login;
`DELETE /logout-session` revokes all logins of the caller; admin user logout
revokes all logins of the named account; global logout includes the administrator.
There is no arbitrary individual-session selector in this API. Username changes
also affect official-client encryption-key derivation.

Preserve these checks in later adapters; do not reopen this completed stage as
missing account administration. Read APIs, policy metadata and UI remain separate.

### 2. Durable sessions — completed single-process SQLite scope

[tower-sessions-sqlx-store 0.16.0 is integrated](durable-sessions.md), with JSON
record adaptation, versioned durable grants, expiry/cleanup and fresh Core bindings
after restart. Revocation is recorded before acknowledgement. Tests cover stale
saves, clean/SIGKILL restarts, mutation/recovery, invalid records and persistence
disable/re-enable. Memory startup clears saved sessions, preventing revival when
persistence is enabled again. Java's shared crash profile explicitly uses H2
`WRITE_DELAY=0`; it does not validate Java's delayed-flush defaults.

Keep the existing grants/admission boundary when adding P2P. Java serialized
sessions, PostgreSQL, multi-process revocation and physical power-loss durability
are not included in this completed scope.

### 3. Integrate login policy and complete account lifecycle

The [lockout core](lockout-core.md) and [mutation checks](lockout-core-mutations.md)
already cover explicit time, bounded storage, threshold/deadline arithmetic and
stale-success tickets. HTTP does not call it yet. Bounded password hashing is not
login-attempt enforcement.

Next: apply this policy before expensive verification and serialize successful
admission with account/session changes; define trusted client-IP extraction,
cleanup scheduling and `PUT /admin/unlock-user`. Preserve the documented Java
policy corrections, including bounded retention, unknown-name tracking and stale
success protection. Do not trust arbitrary forwarded headers as an IP authority.
Add controlled integration checks for concurrent attempts, unlock/revoke/cleanup,
capacity pressure, disabled/deleted/renamed accounts and proxy spoofing.

Separate remaining work: account activity metadata, maximum regular-user count
and opt-in inactive-account purge at startup. Inspect the Java facade/metadata
and actual purge path before freezing that contract. Test optional fields,
concurrent registration at the cap, admin exclusion, disabled purge by default,
explicit timestamp cutoffs and deleted-name reservation/restart behavior. Do not
recreate a confirmed reference defect to claim parity.

### 4. Optional signup and CAPTCHA

Implement `GET/POST /signup` and `GET /captcha`, disabled by default. Reuse account
creation, account-count limits, CSRF and the stage 3 policy; signup does not log the
new user in. Keep the SHA3-512 client credential convention.

Use an evaluated image/CAPTCHA library rather than writing image rendering or
random-number generation. Keep challenge generation/verification separate from
HTTP; choose a maintained dependency during implementation. Match session binding,
replacement, case-insensitive answer validation and one-use consumption, including
failed attempts. Do not require identical image bytes, fonts or noise.

Shared HTTP checks cover disabled mode, PNG response, CSRF, missing/invalid/replayed
answers, session isolation, duplicates and quota. A successful CAPTCHA path needs
an actual solved challenge: record a manual browser test for both servers or use
an independent solver validated on their normal images. Do not add a production
bypass or read a hidden database answer to make a black-box test pass. Deterministic
Rust component tests additionally establish correct-answer consumption and races.

### 5. P2P signaling

Sources: [handler](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/config/P2PWebSocketHandler.java)
and [endpoint configuration](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/config/P2PWebSocketConfig.java).

The [synchronous core](p2p-core.md) and [Java wire contract](p2p-wire-contract.md)
are complete preparation. Remaining implementation: authenticated `/p2psignaling`,
selectable mode/STUN responses, fresh UUIDs, ordered ASSIGNED_ID/PEER_LIST execution,
faithful text/binary conversion, quotas/token bucket, heartbeat/pong timers,
close-code mapping and bounded writers. Reuse Axum/Tokio and authoritative
session admission/revocation; no server-side WebRTC stack is needed.

The sender-field decision is already settled: `fromPeerId` is untrusted payload
preserved unchanged; routing uses the authenticated socket and target. Do not
reinterpret it as authenticated identity. Java's per-user-zero-cap and upgrade/
revoke defects have strict regressions; the Rust adapter must pass them, not just
the passing Java subset. Check malformed JSON, unknown/foreign/stale targets,
concurrent limits, overflow/backpressure, expiry and pending-upgrade revocation.

Java's ping interval is 40 seconds; stale pong means strictly more than 120
seconds, checked on a scheduler tick. The core proofs do not prove timer execution
or close delivery. Logout can revoke signaling, but cannot remotely revoke an
already established client WebRTC channel. A signaling pass is not a transfer
pass: stage 9 must exercise actual client data channels separately.

### 6. Admin read APIs and operational metadata

Implement and test the remaining route groups from the Java controller:

| Methods/routes | Scope |
| --- | --- |
| GET `/admin/all-users`, `/admin/users`, `/admin/user-details` | Role filtering, safe user records, optional metadata |
| GET `/admin/online-users`, `/admin/websocket-stats`, `/admin/server-time` | Live connection counts for each mode, meaningful Rust statistics, epoch response |
| GET `/admin/bfa-snapshot`, `/admin/bfa-snapshot-file` | Tracker map/export from stage 3 |
| GET `/admin/users/page`, `/admin/user-details/page`, `/admin/online-users/page`, `/admin/bfa-snapshot/page` | Pagination envelope, sorting, direction, search, defaults and limits |

Test access control before data retrieval, empty datasets, invalid/large page
parameters, deterministic tie handling, concurrent mutations and no password/hash
disclosure. Preserve `password: null` where required by the user-record contract.
Do not invent email/OTP/password-reset functionality just because nullable fields
exist. Rust diagnostics need not imitate JVM thread names or Spring broker counters;
document representation differences and keep browser consumers functional.

### 7. Browser UI, version/help and ancillary routes

Build an operational home/admin UI on the completed APIs, including account and
session management, password change, signup and tracker/status views. Reuse existing
assets/libraries where appropriate and preserve their licenses. Pixel-for-pixel
Thymeleaf equivalence is not required; forms, permissions, CSRF and workflows are.
Cover `/admin/advance` and `/admin/advance/fragment` as well as the existing `/`.

Add `/server-version`, `/admin/server-version`, `/latest-server-version`,
`/admin/latest-server-version`, `/help`, `/donate`, `/donation-status`, and
`/admin/default-password-status`. Preserve route/access/response contracts while
identifying the Rust implementation honestly. Define update discovery for this
repository; do not advertise a Java release as a Rust update. Test remote lookup
success, timeout and malformed data using controlled HTTP fixtures.

Keep the existing private-file bootstrap; do not introduce Java's shared default
administrator password. Define the default-password prompt response consistently
with that intentional difference. Donation/help destinations must be explicit,
attributed choices; donation support stays disabled by default.

Acceptance: browser smoke tests for USER and ADMIN, escaped user-controlled data,
all normal mutations, session expiry, server restart and usable error handling.
Full browser clipboard interoperability, if claimed, needs the same encrypted
text/image/file checks as the native-client path.

### 8. Configuration and deployment profiles

First complete an operator-setting map: supported Rust equivalent, intentional
difference, or deferred profile for every Java property. Preserve `CLIPCASCADE_*`
names unless aliases are useful; do not silently promise identical `CC_*` flags.

- Add byte-level message-size configuration and decimal MiB discovery behavior.
  Reconcile Java's size settings with Rust's existing 16 MiB wire cap explicitly;
  test overflow, invalid values and boundary transfers. Do not remove safety
  bounds merely to claim unlimited transfer parity.
- Cover timeout semantics, allowed origins, HTTPS/proxy cookie behavior, trusted
  forwarding headers, deployment examples and startup/shutdown. Compare Java's
  stall timeout with Rust's whole-write deadline under a slow but progressing
  transfer before claiming equivalence.
- Add configurable logging and operational retention/export guidance. Classify
  Java BFA cache/disk options and tracker snapshots: match needed behavior with
  bounded Rust storage, not JVM heap percentages or Ehcache internals. Test eviction
  semantics so storage pressure cannot silently reset an active lockout policy.
- PostgreSQL is a separate optional SQLx profile with migrations and the same
  account/session tests. H2/JDBC schema compatibility is not required.
- External STOMP broker support is a separate feasibility/implementation task.
  Trace the actual Java relay and P2S delivery path with a pinned disposable broker;
  select an adequate Rust client only after testing its framing, auth, reconnect
  and delivery semantics. Run legacy/targeted JSON, CCB1, discovery and revocation
  suites against both adapters. Broker failure, reconnect and slow consumers must
  not break ownership or ordering. This remains a single application instance;
  it is not a clustering milestone.

Database import from an existing Java installation, BCrypt migration and retaining
Java cookies are separate migration tools, not missing server protocol features.
Keep them outside the acceptance gate for this feature port unless explicitly requested.

### 9. Interoperability and completion evidence

Run the existing P2S suites after each stage. At relevant milestones exercise the
unchanged official desktop and mobile clients with pinned identities: login,
encrypted text/image/file transfer, disconnect/reconnect, session expiry/revocation
and restart. For P2P, first prove one real transfer between two clients on a local
network; then separately record NAT/STUN reachability cases. Do not require an
arbitrary network to work or mistake signaling-only tests for end-to-end evidence.

Before declaring coverage complete, every endpoint/configuration group in the
inventory must have passing evidence or a named, justified deviation. Record
reference source and JAR identities, Rust revision, profiles, test selections,
failures and limits. Keep known Java defect regressions separate from shared
compatibility results; never silently xfail or skip an incompatibility.

## Verus scope

Use the existing production bodies and independent contracts. The P2S selector,
state transitions and extended routing, P2P peer/routing/quota core and bounded
lockout policy have proofs and mutation evidence; see [verification](verification.md).
Do not describe these completed synchronous proofs as future candidates, or as
proofs of an adapter that does not yet exist.

Remaining integration obligations include authoritative account/version binding,
serialized auth/revoke, stale-event isolation, currentness at transport admission,
and correct effect execution. Extend body proofs only for new synchronous rules;
require an independent model and meaningful negative mutations for new properties.
Storage/crash consistency, HTTP middleware, codecs, timers, writers, CAPTCHA,
cryptography and WebRTC still need their own tests and evidence.
