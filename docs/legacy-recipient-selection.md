# Legacy JSON P2S recipient selection

This document covers the original legacy subset. [P2S extensions](p2s-extensions.md)
and [extended proofs](p2s-verification.md) describe current targeted JSON/CCB1/discovery.
Network execution is implemented separately in the [WebSocket adapter](legacy-websocket.md)
and [delivery layer](legacy-delivery-internals.md). A selected connection is an
eligible snapshot address, not proof of receipt.

The selector handles one accepted legacy JSON publish without
`x-clipcascade-recipients`. Source observations use commit
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; the release JAR is pinned independently.
A reproducible source-to-JAR build is not established. Java paths below are relative
to `reference/java/upstream/`; abbreviated config/controller/service paths are under
`ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/`.

## Rules and provenance

| Rule | Pinned Java source | Core representation |
| --- | --- | --- |
| Recipient belongs to sender's authenticated user | API.md:520–525; controller/ClipCascadeController.java:181–202; service/P2SDeliveryService.java:225–237 | Internal user-ID equality |
| Delivery requires valid logins | config/SecurityConfiguration.java:65–78,86–99; service/SessionService.java:75–89; service/LiveWebSocketService.java:68–88 | Explicit sender/candidate validity at snapshot time |
| Ready `/user/queue/cliptext` subscription | API.md:467–480,520–521; config/StompWebSocketConfig.java:67–95,113–125; P2SDeliveryService.java:104–131 | Readiness separate from socket presence |
| Default sender echo; opt-out removes only sender connection | P2SDeliveryService.java:218–244; API.md:545,588–590 | Connection-ID and sender-option check |
| Receive limit excludes others only when known size exceeds known finite limit | P2SDeliveryService.java:206–215,224–244 | Inclusive size<=limit; missing size/limit does not filter |
| Sender echo is exempt from receive limit | P2SDeliveryService.java:242–244; API.md:588–590 | Skip size comparison only; keep login/user/subscription checks |

Java's unfiltered path uses `convertAndSendToUser`, while filtered delivery enumerates
user sessions and addresses session IDs; the broker applies subscriptions. Rust
combines these conditions explicitly without reproducing Spring's distributed registries.

## Snapshot and trust boundary

```rust
select_legacy_recipients(
    publish: &LegacyPublish,
    connections: &[ConnectionSnapshot],
) -> Vec<ConnectionId>
```

`ConnectionSnapshot`: id, user_id, login_valid, subscribed, receive_limit:Option<u64>.
`LegacyPublish`: user_id, sender_id, sender_login_valid, no_self_echo,
content_size:Option<u64>. Snapshot UserId/ConnectionId are u64 aliases, not HTTP
login/subscription IDs. Core has distinct identity types and converts owned state.
Eligibility is computed by the verified function, not supplied as a trusted flag.

There are no `requires`: revoked logins, duplicate IDs and all u64 values are accepted.
Soundness/completeness concern the supplied snapshot. Unique input IDs imply unique
output; duplicate inputs are neither rejected nor deduplicated. With contradictory
same-ID records, soundness means an eligible matching record exists. Applying this
to actual connections requires authoritative unambiguous input.

Core derives sender identity/options and validity from connection/login records.
Disconnect/revoke exclude affected connections. Readiness belongs to the exact
current generation and requires an active clipboard subscription; socket presence,
binary capability and update opt-in cannot substitute. The original snapshot covered
all slots; [per-user indexing](user-routing.md) now constructs an equivalent relevant
snapshot without foreign/history scans. Completeness never covers unregistered sockets.

The adapter authenticates, binds external sockets to internal identities, normalizes
fields, installs/removes subscriptions and emits logout/expiry/password revocation.
Core reads no clocks/session store. A username in JSON cannot select routing identity.
Multiple STOMP subscriptions require adapter frame expansion; unique connection
selection is not exactly-once delivery.

Java's send path does not reread each recipient's HTTP session; authentication and
revocation occur in other layers. A snapshot proof therefore does not establish
all Java race outcomes or validity until an eventual write. `delivery_is_current`
checks both endpoints; the adapter atomically coordinates it with transport admission.
Already admitted bytes cannot be recalled.

## Wire normalization

- CONNECT/STOMP no-self-echo is enabled only by exact string `true`
  (P2SDeliveryService.java:60–79). It is the sender's preference, not a candidate's
  refusal of other messages.
- Receive limit accepts `unlimited` or 1–16 decimal digits with value<=9007199254740991.
  Missing/invalid/unlimited means no finite limit; 0 is a real limit
  (lines 46–48,68–76,241–244).
- `metadata.contentSizeBytes` accepts integer 0..9007199254740991 only. Negative,
  fractional, string, oversized and missing values mean unknown. Java accepts
  integral number types, not floating-point (lines 206–215); JSON 4.0 must not become 4.
- Size describes original UTF-8 text, image bytes or summed file contents, without
  JSON/Base64/encryption overhead. It is sender-declared and unverified; receivers
  must validate decoded size (API.md:584–592).

The safe-JSON-integer domain is an adapter rule, not a connection-count bound or
proof precondition. Core handles wider u64 values without making them wire-valid.
Transport/buffer/memory limits are separate from receive limits
(StompWebSocketConfig.java:162–230).

## Independent checks and exclusions

`tests/contract/test_contract.py` covers legacy echo/user isolation, Unicode/NUL,
no-self-echo, size 4 against limits 1/3/4, logout of one login and password-change
revocation. It does not import Rust. Standard fixtures confirm readiness by updates;
legacy fixtures use observable clipboard probes. Core tests add unknown/malformed
sizes, zero limits, absent subscriptions and rule combinations with independent expectations.

Targeted JSON requires binary opt-in and restricts recipient IDs, potentially excluding
sender independently of no-self-echo (P2SDeliveryService.java:174–184,223,240;
API.md:573–590). It must not be passed to the legacy selector as ordinary broadcast.
CCB1, discovery, envelope parsing, ordering, queues, writers, backpressure, auth and
network races are outside this selector. State transitions/effect validation and
later extension modules cover their own explicitly documented scopes.
