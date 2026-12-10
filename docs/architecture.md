# Rust server architecture and stack

Current integration: [account-policy/P2P review](account-policy-p2p-review.md); historical
[baseline audit](documentation-audit.md). The direction was agreed
on 2026-11-25; HTTP integration followed on December 5.
The synchronous core, HTTP authentication and P2S/P2P WebSocket adapters are now
implemented. See [HTTP/auth](http-auth.md), [legacy wire contract](legacy-websocket.md)
and [P2S extensions](p2s-extensions.md) for exact scope.
The [Java comparison](java-comparison.md) separates architectural choices from
reproduced defects and remaining features.

## Compatibility boundary

Preserve the client-visible contract: endpoints, forms, cookies/CSRF, redirects,
statuses, response structures, WebSocket/STOMP, capabilities, delivery rules and
revocation. Optional [P2P signaling](p2p-network-adapter.md) is implemented.
[HTTP lockout](http-lockout-integration.md) runs before hashing; the owner
checks account/version and consumes the one-use success ticket before admission.
TCP ConnectInfo is authoritative unless an explicitly trusted proxy supplies a
valid X-Forwarded-For chain. Trackers reset on every process restart.

Internal Java classes, Spring DI, JPA/H2 tables and broker mechanisms need not be
reproduced. Database migration, BCrypt import and old HTTP-session preservation
are separate tasks. The incoming SHA3-512 digest remains part of the stock-client
protocol; stored credentials can use a different format. Use library cryptography.
The server does not need the clipboard encryption key.

The default profile is `p2s-memory-sessions`: HTTP, legacy/targeted JSON,
capabilities, recipient updates and CCB1. Capability declaration, subscription
readiness and permission to receive are distinct conditions.

## Cryptography and transport

The pinned desktop client derives a 256-bit key with PBKDF2-HMAC-SHA256 and uses
AES-GCM for clipboard encryption; see its
[cipher manager](../reference/java/upstream/ClipCascade_Desktop/src/utils/cipher_manager.py).
The username participates in key derivation, so account rename requires client
reconfiguration. The login SHA3-512 digest is a separate wire credential; Rust
hashes it with salted Argon2id for storage. The server relays opaque clipboard
content and does not implement client encryption or hold its derived key.

`main.rs` binds a TCP listener and serves plain HTTP/WebSocket. There is no native
TLS listener. The Secure cookie option changes only a cookie attribute; HTTPS/wss
requires TLS termination outside this process. Compose terminates TLS at Caddy or an existing proxy; see the
[deployment guide](docker-compose.md) and [runtime evidence](docker-compose-review.md).
Loopback HTTP tests alone do not establish reverse-proxy/TLS interoperability. Verus proves neither
cryptographic primitives nor this transport stack.

## Library choices

| Area | Choice/direction | Application responsibility |
| --- | --- | --- |
| Async runtime | Tokio | Application task startup/shutdown |
| HTTP/WebSocket | Axum, Tower | Routes, compatible responses, transport parameters |
| HTTP sessions | tower-sessions | Cookie/expiry policy and connection/login binding |
| Authentication | axum-login | User backend, credentials, roles and response adaptation |
| Database | SQLx with SQLite | Schema, queries and transaction boundaries |
| Persistent sessions | tower-sessions-sqlx-store 0.16.0 | JSON envelope, durable grants, serialized revocation and expiry cleanup |
| JSON/buffers | Serde, bytes::Bytes | Envelope models and validation |
| Channels/timers | Tokio; tokio-util if needed | Budgets and overflow/disconnect policy |
| Diagnostics | tracing, future | Events/metrics without clipboard contents or credentials |

Pinned HTTP dependencies include Tokio 1.54.1, Axum 0.8.9, axum-login 0.19.0,
tower-sessions 0.15.0, SQLx 0.9.1, Argon2 0.6.0 and CSRF 0.1.4. In-memory sessions
use tower-sessions-moka-store 0.16.0 and library expiry. Opt-in durable sessions
use tower-sessions-sqlx-store 0.16.0 with the same HTTP policy; see
[durability and restart recovery](durable-sessions.md). `Cargo.lock` pins the full
graph. `server/Cargo.toml` defines no package `[features]` or alternate database/
broker modes. SQLx enables SQLite, migrations, macros and the Tokio runtime;
Axum enables WebSockets. Both session stores are built in; the environment chooses
the store at startup. The process and crate are single-instance; PostgreSQL, external brokers,
multiple nodes, tracing and tokio-util are not claimed
as implemented merely because they appear in this direction table.

`axum-login` checks `session_auth_hash` when loading authorization. The backend
also checks Core LoginId and serializes admission/revocation against credential
version. Open and pre-CONNECT sockets are closed on revocation; writers recheck
login validity before transport admission. Cookie-only sessions would not preserve
this revocation behavior without another mechanism.

## STOMP codec decision

An [executable evaluation](stomp-codec-evaluation.md) tested `stomp-parser 0.8.0`
and `iridium-stomp 0.6.0` with the pinned Rust toolchain. Fixing observed defects
would require an application framing/header scanner ahead of the library, so the
server implements a bounded, version-aware byte codec. `upwell-axum` was a
server-component candidate, not a completed evaluation.

The acceptance criteria remain: STOMP 1.0/1.1/1.2 negotiation; partial/multiple
frames; LF/CRLF and escapes; byte `content-length`; NUL/non-UTF-8 binary bodies;
opaque CCB1; heartbeats and errors; connection-specific routing and destination
authorization; bounded buffers/order; compatible dependencies and usable APIs.
A 1.2-oriented client library is not by itself a compatible server implementation.

## CSRF and ownership

`axum-tower-sessions-csrf 0.1.4` generates, stores and validates session tokens.
The adapter promotes URL-encoded `_csrf` into a header before library validation;
an explicit client header wins. HTML and `/csrf-token` use that mechanism, and
login rotates token and session ID. Anonymous CSRF failures preserve Java's
redirect behavior. Safe requests do not create CSRF sessions unnecessarily.

One Tokio owner task and a bounded 128-command channel own the account registry
and Core. There is no custom actor framework. `ractor` remains a candidate only
if supervision/lifecycle requirements justify it; its suitability is untested.

```text
HTTP forms/API -> auth/session libraries -> application commands
WebSocket -> STOMP adapter              -> application commands
application commands -> Core -> effects -> connection writers
                       storage <-> account/session services
```

LoginId, ConnectionId, SubscriptionId and PeerId represent different identities.
Core has no I/O or hidden clock reads. The owner serializes authentication admission
and revocation and awaits only local SQLite operations. Argon2 runs outside it,
with at most four concurrent calculations; account ID and credential version are
rechecked before admitting a result.

Durable password, username, enabled-status changes and deletion finish before synchronous Core revocation and
command acknowledgment, without intervening network I/O. Canceling an HTTP request
does not cancel an already accepted mutation. Splitting state by user must preserve
login/generation/subscription history while stale events remain possible. Replacing
Core requires an independent namespace or terminating every old event/effect source.

```text
authenticated commands -> Core transitions -> Deliver / Close
effect + current Core -> delivery_is_current -> transport admission
```

Core distinguishes authentication replay from a fresh login, preserves revocation,
rejects stale generations and derives publishing identity from owned state. Selector
policy checks ownership, login validity, subscription readiness, echo/opt-out and
receive limits. A revision ticket and short gate around `start_send` make writer
admission atomic against state changes, without awaiting the network under the gate.
A check followed by an unprotected write would not establish that boundary.

See [state contract](legacy-state-core.md), [recipient policy](legacy-recipient-selection.md)
and [delivery internals](legacy-delivery-internals.md). Verus proves selected
synchronous bodies; Kani, TLA+/TLC and Loom remain optional tools, not completed checks.

## Delivery and resources

Each connection has one ordered writer and bounded queues. The owner never waits
for a slow network write. Overflow closes the slow connection; silently replacing
queued messages with the latest value would change delivery semantics. Budgets
account for message count and bytes per connection, user and process. Shared
`Bytes` do not imply zero copies during all serialization/transmission steps.
Revocation must not wait behind large queued payloads. Already admitted bytes
cannot be recalled.

Java already preserves receive/publication order, bounds outbound buffers and
closes revoked sockets. These are not new Rust advantages. Java/Tomcat write timeout
tracks transmission progress; a whole-message timeout can terminate a slow but
progressing transfer and is not automatically equivalent. Timeout and failure
semantics require explicit tests.

The core makes transitions deterministically testable without a network. Resource
claims need comparable measurements: see [measured Java/Rust results](performance.md)
and [routing A/B](routing-performance.md), with their exact revisions and limits.
P2P is a separate signaling adapter sharing accounts, sessions and revocation;
it does not require a server-side WebRTC data channel.

## Delivery sequence and remaining work

1. Legacy snapshot selection, Verus and independent property tests: implemented.
2. Login/connect/subscribe/disconnect/revoke/publish state transitions: implemented.
3. HTTP library integration, accounts, sessions and administrative subset: implemented.
4. STOMP and legacy relay with bounded writer/revocation interleavings: implemented.
5. Capabilities, recipient updates, targeted JSON and CCB1: implemented.
6. Stock desktop checks and selected benchmarks: recorded in separate reports.
7. Explicit session/account controls, bounded generated wire/lifecycle tests and
   portable replay: implemented; see [controls](account-session-controls.md) and
   [properties](protocol-properties.md).
8. Independent [P2P core](p2p-core.md), proof and model tests: implemented;
   HTTP/WebSocket adapter, live P2P mode and restart checks are implemented.
   Its owner checks both endpoints before a revision-gated writer admission.
9. Opt-in SQLite sessions/restart recovery: implemented; see [durable sessions](durable-sessions.md).
10. HTTP lockout and [account lifecycle](account-lifecycle-policy.md) are implemented,
   including activity metadata, atomic USER quota and opt-in startup purge.
   Local stock Linux P2P transfer is recorded in [client E2E](p2p-client-e2e.md).
   Remaining admin read APIs, signup/CAPTCHA,
   mobile E2E and wider deployment/load coverage: separate future tasks.

The [remaining Java feature plan](remaining-java-port.md) inventories these gaps,
orders the implementation slices and defines shared-test and proof gates.

## Sources considered

- [Axum 0.8.9](https://docs.rs/axum/0.8.9/axum/), [tower-sessions 0.15.0](https://docs.rs/tower-sessions/0.15.0/tower_sessions/), [axum-login 0.19.0](https://docs.rs/axum-login/0.19.0/axum_login/)
- [SQLx 0.9.1](https://docs.rs/sqlx/0.9.1/sqlx/), [session stores](https://docs.rs/crate/tower-sessions-sqlx-store/latest/features)
- [Tokio channels](https://docs.rs/tokio/latest/tokio/sync/mpsc/), [CancellationToken](https://docs.rs/tokio-util/latest/tokio_util/sync/struct.CancellationToken.html), [Bytes](https://docs.rs/bytes/latest/bytes/struct.Bytes.html)
- [stomp-parser](https://docs.rs/stomp-parser/latest/stomp_parser/), [iridium-stomp](https://docs.rs/iridium-stomp/latest/iridium_stomp/), [upwell-axum](https://docs.rs/crate/upwell-axum/latest)
- [CSRF validation](https://docs.rs/axum-tower-sessions-csrf/latest/src/axum_tower_sessions_csrf/validation.rs.html), [ractor](https://docs.rs/ractor/latest/ractor/)

RustDesk was consulted for connection lifecycle, timeouts and pending-generation
techniques, not as a substitute for ClipCascade fan-out rules:
[relay_server.rs at 680b6039](https://github.com/rustdesk/rustdesk-server/blob/680b60395ecf99a76f74a1d934e453bb6e5e0aa2/src/relay_server.rs).
