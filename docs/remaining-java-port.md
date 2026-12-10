# Remaining Java feature port

Planning baseline: 2026-12-09, Rust `ef8e1d0`, Java source
`2f027d88b2a6b4f77d2b100840072df17343d3d8`. This is a backlog, not a statement
that the listed functions or tests are implemented. The Java release JAR is
pinned separately in [the manifest](../reference/java/manifest.json); each new
profile must establish what that artifact actually does before using it as an oracle.

The objective is client-visible feature coverage of this Java revision, with
independent Rust internals. Preserve the working P2S profile throughout. No change
to the Java reference, dependency pins or production code is part of this plan.

## Inventory at the planning baseline

The inventory was checked against the [Java API](../reference/java/upstream/ClipCascade_Server/API.md),
[HTTP controller](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/controller/ClipCascadeController.java),
[configuration](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/config/ClipCascadeProperties.java)
and the [Rust router](../server/src/http.rs), [config](../server/src/config.rs)
and [account schema](../server/migrations/0001_users.sql).
Endpoint presence alone does not establish equivalent behavior.

| Area | Current Rust coverage | Remaining work / stage |
| --- | --- | --- |
| P2S transport | HTTP auth, STOMP, legacy/targeted JSON, CCB1, discovery and revocation implemented | Preserve coverage; broaden configuration boundaries in stage 8 |
| Account mutations | Register/delete, password changes, enabled flag on registration | Enable/disable existing accounts, rename, explicit session revocation: stage 1 |
| HTTP sessions | In memory; account data persists in SQLite | Opt-in durable sessions and restart recovery: stage 2 |
| Login/account policy | Password verification, disabled-account denial, bounded hash concurrency | Brute-force tracking/lockouts, unlock, account cap, activity metadata and inactive-account purge: stage 3 |
| Public signup | Absent | Signup form, CAPTCHA and registration flow: stage 4 |
| P2P | Absent; `/server-mode` reports P2S and `/stun-url` is empty | Signaling, peer lifecycle, limits and liveness: stage 5 |
| Admin read APIs | Absent | User lists/details, online users, tracker snapshots, pagination, statistics/time: stage 6 |
| Browser application | Minimal login/logout/home pages | Useful home/admin UI and supporting metadata/help routes: stage 7 |
| Operator options | SQLite, bind/origin/cookie/TTL and integer MiB settings | Byte-size override, deployment/logging controls, PostgreSQL and external broker profiles: stage 8 |
| Client/deployment evidence | Recorded desktop P2S experiment and specific benchmarks | New-mode desktop/mobile and proxy checks: stage 9 |

## Implementation progress

The inventory above records the original gap analysis. Subsequent work:

| Stage | Implemented slice | Still remaining |
| --- | --- | --- |
| 0 | Bounded Hypothesis wire/lifecycle scenarios, per-example isolation, JSON corpus/replay | Broader rule-based state machine, additional profiles and malformed-wire fuzzing |
| 1 | Three explicit logout routes, enable/disable and rename, shared tests and account regressions | No remaining implementation in this stage's defined scope |
| 2 | Opt-in SQLite sessions, durable revocation, restart/crash recovery and shared Java/Rust checks | No remaining implementation in the single-process SQLite slice; PostgreSQL is optional |
| 3 | Bounded synchronous lockout core with Verus, model and mutation checks | HTTP/trusted-IP integration, unlock routes and remaining account policy |
| 5 | Independent synchronous peer/routing/quota core with Verus and proptest; Java wire contract and network runner | WebSocket/auth adapter, heartbeat scheduling and real-client P2P transfer |

See [account controls](account-session-controls.md), [P2P core](p2p-core.md) and
[protocol properties](protocol-properties.md), [durable sessions](durable-sessions.md),
[lockout core](lockout-core.md) and [P2P contract](p2p-wire-contract.md). The next
integration slices are HTTP login policy and the P2P adapter. PostgreSQL and an
external STOMP broker are optional deployment choices, not v1 blockers.

Java has an external STOMP broker option. That does **not** establish a working
multi-node application: live peers, revocation and account state need their own
coordination. Clustering is outside this port backlog unless a separate requirement
and supported reference behavior are established.

## Delivery order

Use small implementation tasks followed by review and integration. Stage 0 starts
with stage 1 and grows with each feature; it is not a prerequisite to build every
future test before doing useful work. Stage 5 can follow stage 2 if P2P becomes
the priority, but requires its own admission and rate-limit tests. Stage 6 consumes
the account metadata/tracker work from stage 3; stage 7 consumes the APIs.

### 0. Extend the shared test harness as features arrive

Keep `p2s-memory-sessions` as the existing baseline. Introduce explicitly configured
profiles for durable sessions, signup, P2P and external broker as those stages land.
Both runners must map a profile to actual configuration and record it in reports;
today they force P2S, memory sessions, disabled signup and an internal broker.
Unknown profiles fail. A selected profile with missing behavior fails rather than
skipping tests. A deliberate selection of a smaller suite is reported as such.

Add Hypothesis to Python/pytest for generated protocol actions, in addition to
the existing Rust proptest models. Start with login/revoke sequences in stage 1,
then add restart, account policy and P2P peer sequences. Introduce a versioned,
sanitized JSON scenario/replay format and retain minimized failures as regression
fixtures. Reset accounts/connections or disposable servers for every generated
example and shrink attempt. A seed alone does not reproduce network scheduling.

The same scenario and independent assertions run against both languages; only
process setup differs. Tests never read the server database or import server code.
A runner can expose a restart operation while preserving its disposable data
directory and endpoint. Time-based network tests use short configured durations
and bounded deadlines; pure policy tests receive explicit time values.

### 1. Complete account and session mutations

Split into two tasks:

1. `DELETE /logout-session`, `/admin/logout-user-session`,
   `/admin/logout-all-sessions`, using the existing Core revocation paths.
2. `PUT /admin/toggle-user-status` and `/admin/update-username`, including durable
   updates, credential-version changes and serialized admission/revocation.

Despite its name, `/admin/logout-user-session` revokes **all sessions of the named
user**. `/logout-session` revokes all logins of the caller. Global logout also
revokes the administrator. A single arbitrary-session selection API is not present
in this reference and must not be invented as a compatibility requirement.

Acceptance: anonymous/USER/ADMIN permissions, CSRF, reference response shapes,
unknown users, empty/invalid inputs, duplicate/case-sensitive names, self/admin
operations, repeated requests and disabled-account login. Existing cookies and
open or pre-CONNECT sockets lose access after revocation; unrelated users survive
user-scoped operations. Exercise concurrent old-password verification, queued
delivery, rename and disable. Failed database changes must not partially rename
an account or leave an acknowledged mutation without revocation.

Use stable internal account IDs rather than routing by a mutable display name.
Document that a username change affects official-client encryption-key derivation.
Keep existing stronger username validation and document any newly confirmed Java
defect instead of reproducing it.

### 2. Durable sessions and restart recovery

Source: [Java session configuration](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/config/SessionPersistenceConfiguration.java)
and [session service](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/service/SessionService.java).

Keep memory storage as the default; add an opt-in SQL session store. Evaluate the
existing planned `tower-sessions-sqlx-store` candidate against the pinned session
and SQLx dependencies before choosing a version. Use a library for storage/expiry;
the application still owns authorization and Core binding.

Do not merely replace Moka with SQL. A persisted cookie must be revalidated against
current account state/version and obtain a fresh process-local Core login binding
after restart. Old Core identifiers/events must never be interpreted in a new
process as authorization. Decide and test how user/global logout is durably recorded
before acknowledging it, including races with session saves and abrupt termination.

Acceptance: reuse the same cookie across a clean restart; reconnect WebSockets;
expiry survives restart; logout, password/status/name changes and deletion remain
revoked after restart. Test a crash after durable mutation, concurrent saves, cleanup
of expired sessions, corrupted/missing records, and database unavailability.
Memory mode still loses sessions on restart. Disabling persistence must prevent
old saved sessions from returning when it is enabled again, as in Java. Preserve
cookie/CSRF behavior without promising reuse of Java's serialized sessions.

### 3. Brute-force protection and account lifecycle

Sources: [brute-force service](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/service/BruteForceProtectionService.java),
[account facade](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/service/FacadeUserService.java)
and [user metadata](../reference/java/upstream/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/service/UserInfoService.java).

Separate tasks: login-attempt policy and `PUT /admin/unlock-user`; then account
metadata, maximum regular-user count and opt-in inactive-account purge at startup.
Track the reference's per-username/per-IP attempts, unique-IP threshold, increasing
lock durations, successful-login reset behavior and scheduled cleanup. Bounded
password hashing already exists but is not a substitute for these policies.

Use a pure policy with explicit time and independent proptest/Hypothesis models.
Library rate-limit primitives are candidates, not assumed matches for Java's
account/IP policy. Check counters/duration overflow, exact threshold boundaries,
simultaneous attempts, cleanup/unlock races and bounded tracker growth. Use trusted
proxy configuration for client IPs: Java's IP resolver reads caller-supplied headers;
do not silently inherit that trust boundary. Record the chosen deviation and test
that arbitrary forwarded headers cannot bypass lockouts.

Acceptance includes metadata updates on signup/login/password change, null/optional
record fields, concurrent registration at the account cap, admin exclusion from
the cap/purge, disabled purge by default, and explicit timestamp cutoff cases.
Inspect the actual startup purge path before freezing its contract. Deleted-name
reservations/tombstones and restart cleanup need an explicit decision; do not
recreate a known reference defect simply to match it.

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

Split into: pure peer-state/routing core; authenticated WebSocket adapter; liveness
and quotas; real-client interoperability. Reuse Axum/Tokio, session admission,
revocation and bounded writers. No server-side WebRTC media/data-channel stack is
needed: clients exchange clipboard data directly.

Implement a selectable P2P mode, `/p2psignaling`, `/server-mode` and `/stun-url`.
Match fresh peer IDs, ASSIGNED_ID before PEER_LIST, same-user full peer snapshots
including self, join/leave/reconnect behavior, and routing of OFFER/ANSWER/
ICE_CANDIDATE. Cover unknown targets/types, malformed JSON, text and reference
binary-as-UTF-8 behavior, per-peer ordering and backpressure. Java forwards the
claimed `fromPeerId` unchanged: explicitly settle spoofed-sender handling against
the identity invariant and clients, then document/test any intentional deviation.

Add ping/pong liveness (Java: 40-second ping, 120-second stale-pong threshold),
global/per-user connection limits, and the optional per-connection token bucket.
Prove/test count and token boundaries without sleeps in the pure core; verify
timer, close-code and silent-drop behavior separately over the network. Revoke
signaling sockets on logout/account changes. This cannot remotely revoke an already
established WebRTC channel; that is a client responsibility.

Acceptance: two peers connect and negotiate, a third joins/leaves, foreign users
cannot route to or discover each other, stale events cannot affect replacement
peers, revoked senders cannot obtain new delivery admission, and limits remain
correct under concurrent connects. A signaling pass is not a WebRTC transfer pass;
stage 9 must exercise actual client data channels.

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

Start from the existing verified Core, not a replacement model. Stage 1 should
reuse established revocation proofs; extend contracts only for genuinely new
transitions. Candidate new proof targets are:

| Area | Property to establish in actual executable bodies |
| --- | --- |
| Account/session admission | Stale credential generations cannot authorize a new live binding; affected-user revocation preserves foreign users |
| P2P peer state and routing | Unique live identities, complete same-user snapshots/recipient selection, no foreign delivery, stale-event isolation |
| Connection quotas/token bucket | Counters stay within configured bounds, refill/consume arithmetic cannot overflow, rejected admission leaves valid state |
| Lockout policy | Explicit time/counter invariants and safe timeout arithmetic, if implemented as a small synchronous policy |

For each selected property, write an independent contract, check the production
body, and require a meaningful negative mutation plus runtime witness. Storage
crash consistency, session middleware, CAPTCHA rendering, timers, WebRTC and
asynchronous transport require integration tests; a Verus result does not prove them.

## Original first implementation task (completed within stage 1)

Implement only stage 1's three explicit logout routes, with shared Java/Rust
permission/CSRF/response/revocation tests and a first small generated sequence of
multiple logins, user-scoped logout and global logout. Confirm HTTP denial and
WebSocket closure/admission behavior, including the caller's session, unrelated
users, repeated requests and logout followed by a fresh valid login. Preserve
ordinary `POST /logout` as current-login-only. Review before extending to rename,
disable or durable session recovery. This is a concrete next slice; the rest of
this document does not authorize starting every implementation at once.
