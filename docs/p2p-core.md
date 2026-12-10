# P2P synchronous core contract

This document specifies the synchronous stage-5 core. The
[network adapter](p2p-network-adapter.md) now connects `/p2psignaling`, shares
authentication/revocation and executes bounded ordered effects. No server WebRTC
data channels are created; the core proof does not prove the adapter.

## Reference and identity decision

Source inspected: `2f027d88b2a6b4f77d2b100840072df17343d3d8`,
`P2PWebSocketHandler`, `P2PWebSocketConfig`, `P2PScheduledTasks`, and API sections
“P2P: signaling” and “Signaling liveness and limits”. Source and release JAR are
independently pinned; this slice makes no fresh JAR/network compatibility claim.

The adapter supplies a verified stable account identity and a stable authentication
event. Replaying that event cannot revive a revoked login. Registration and
revocation must be serialized with authoritative authentication/version checking.
A fresh authenticated event after revocation can create a fresh login.

A connection handle is an adapter-owned ID plus a core-assigned, never-reused
process-local generation. A UUID is supplied by the adapter as its 128-bit value;
the core rejects reuse, including historical UUIDs. The adapter generates and
formats UUIDs, binds handles to sockets, and never accepts handles from wire JSON.
Disconnect followed by connect may reuse the adapter connection ID, but obtains
a fresh generation and peer UUID. Core replacement requires a separate namespace
for outstanding callbacks/effects. History is retained; exhaustion fails closed.

Routing uses the authenticated socket handle and `toPeerId`, never the claimed
`fromPeerId`. The core passes an immutable payload reference, without parsing it.
The integrated adapter corrects the earlier Java-compatible sender-preservation
policy: missing, null, forged or nonsensical sender values are rewritten to the
socket's canonical peer UUID. Already canonical envelopes retain original bytes;
rewritten envelopes retain all other JSON values. See the strict spoofing tests
and intentional deviation in [the adapter contract](p2p-network-adapter.md).
Unknown types/targets produce no delivery. Self-routing remains allowed.

Join emits ASSIGNED_ID first, then full same-user PEER_LIST snapshots to every
live peer including self. Leave/revoke emits Close effects for removed handles
and updated lists for survivors. Snapshot order is deterministic insertion order
but is not part of the wire contract. Effects are ordered instructions, not I/O.

## Limits and time

Global/per-user caps are optional, with no arbitrary built-in limit. `None` maps
to Java `-1`; nonnegative values map to exact caps. Other negative configuration
values must be rejected by the adapter. A zero cap admits no connections. Java's
per-user check skips the first connection when its room does not exist, so a
per-user cap of zero admits one: this is an intentional correction to the quota
invariant, covered by a regression. Counts cover admitted live peers; pending
handshakes/transport accounting belong to the adapter.

The optional token bucket uses integer millitokens, explicit milliseconds and
capacity/refill equal to the configured positive per-second rate. Nonpositive
reference rates map to disabled. A backward clock grants no refill and does not
move the previous timestamp backward. Empty text bypasses consumption; the
adapter consumes for every other frame before parsing, including unknown or
malformed messages. Java uses double arithmetic; exact rational millisecond
accounting intentionally avoids floating rounding at token boundaries.

Heartbeat scheduling (40 seconds), pong aging (>120 seconds), close codes,
binary UTF-8 conversion, parsing, bounded queues, writer admission and effect
execution are implemented by the separately tested adapter. Revocation cannot recall admitted bytes or
close an already established client WebRTC channel.

## Public API and integration sequence

Import `clipcascade_rs::p2p`; it is independent of the P2S `state::Core`.

| API | Purpose and result |
| --- | --- |
| `Core::new/default` | Empty state; private tables establish the invariant |
| `register_login(user, event)` | Returns a process-local login index; valid replay is idempotent, revoked or wrong-owner replay fails |
| `join(login, connection, uuid, limits)` | Returns `(Some(Key), ordered effects)` on admission; `(None, [])` on invalid/revoked login, quota, collision or exhaustion |
| `leave(key)` | Retires exactly this generation; emits Close and survivor lists; stale/missing is a no-op |
| `logout(login)` | Revokes this authentication event and all its peers; other logins of the same user survive |
| `revoke(user)` | Revokes every existing login and peer of this stable account; foreign state survives |
| `snapshot(user)` | Full duplicate-free live peer list including self, if connected |
| `route(sender, target_uuid, kind, payload_id)` | Returns at most one `Delivery`; preserves immutable payload reference and parsed kind |
| `is_live`, `delivery_is_current` | Recheck exact socket generation, both endpoints, supported kind and account equality |
| `count(None/Some(user))`, `below` | Exact admitted-live counts and exclusive admission boundary |
| `Bucket::new(rate, now_ms)`, `consume(now_ms)` | Explicit-time optional per-socket rate policy; `0` disables |
| `peers`, `logins` | Read-only process-local records, including tombstones |

`connect`, `disconnect`, `revoke_login` and `revoke_user` are the lower-level
verified transitions, useful for policy tests. They do **not** construct lifecycle
effects; the production adapter uses `join/leave/logout/revoke` so notifications
are not omitted. Reconnect is `leave(old)` followed by a fresh `join`, with a new
UUID. Simultaneously live sockets must have distinct adapter connection IDs.
`None` admission is intentionally compact; wire close-code/error mapping and
operator diagnostics remain adapter responsibilities.

Adapter flow (separately tested, not established by this proof):

1. Under the same authority gate as account/session revocation, validate the
   current authenticated account/version and register its stable auth event.
2. Supply a fresh UUID, unused live socket ID and normalized configured caps to
   `join`; enqueue its effects in order, without network awaits inside the gate.
3. Retain a separate optional Bucket slot for the returned Key. As in Java,
   initialize it full at the first nonempty frame using that frame's time. Empty
   text bypasses both initialization and consumption. Consume before parsing
   nonempty messages; silently drop when denied. Decode type/target, call `route` and canonicalize the sender before enqueue.
4. Execute ASSIGNED_ID/PEER_LIST through the target's ordered bounded writer.
   `Peer` includes internal user/login/handle data: serialize **only UUIDs** in
   the wire peer list. Snapshot membership describes the transition that emitted
   it; do not merge snapshots or invent JOIN/LEAVE deltas.
5. Coordinate `is_live` for control writes and `delivery_is_current` for signaling
   with actual transport admission atomically against state changes. There must
   not be an unprotected check-then-write gap. Close effects must address the exact
   Key, never a replacement socket selected only by adapter connection ID.
6. Dispatch logout/user mutations into both the established P2S owner and this
   P2P network state within the same auth owner. Remove the exact Key's bucket on leave.

Callers may change caps between operations; successful admission obeys the caps
passed to that call. Lowering caps does not evict existing peers. There is no global
counter mutated outside admission, no RNG, no clock read, no Tokio and no I/O.

History is deliberately append-only: auth events, UUIDs and generations cannot
revive after deletion. Lookup/admission/snapshot scans are linear in retained
history; user-wide revocation currently scans peers for each matching login
(O(logins × peers)). Lists allocate a complete room snapshot for each recipient. This first slice makes no throughput/memory claim.
Compaction needs a separate epoch design before removing tombstones. Allocation
failure/abort is not covered by the arithmetic proofs.

## Formal and runtime boundaries

The existing `tools/verify_verus.py` targets real `server/src/lib.rs`, so adding
`pub mod p2p` includes the same executable bodies Cargo builds. No runner target
substitution, `assume`, `external_body`, axiom or alternative runtime body is used.

| Executable body | Established formal property |
| --- | --- |
| constructors and all state transitions | Well-formed state preserved: unique auth events/UUIDs, unique live socket IDs, generation/index correspondence, immutable account/login ownership, live implies valid login |
| register_login | Returned login is valid and matches user/event; previous records unchanged; failure leaves state unchanged |
| connect | Exact appended peer on success, exact generation, live admission, unchanged old records, configured count bounds; failure leaves state unchanged |
| disconnect | Exact key only; stale no-op; other records unchanged |
| revoke_login/revoke_user | Exact invalidation of selected logins/peers, including foreign-record preservation |
| snapshot | Sound and complete same-user live membership, no duplicate records, length bound |
| route | Sound live same-user target with supported kind and preserved sender/payload; no result iff unsupported kind or no eligible target |
| delivery_is_current | Exact live endpoints/kind/account predicate, invalidated by either revoke/disconnect |
| count/below | Exact filtered count, bounded by registry length, no counter overflow, exact cap comparison |
| join | Admission invariant and ASSIGNED_ID first on success; failure emits nothing |
| Bucket | Bounded credit, exact rational refill/charge, exact allow/deny boundary, backward-clock timestamp behavior and no machine overflow |

Only `well_formed` (and bucket `valid`) are state preconditions; private fields,
constructors and verified transitions establish them inductively. No artificial
maximum sequence length or connection count is assumed. Authentication truth,
UUID generation/formatting, stable IDs, parsed type/target and immutable payload
storage are adapter obligations, not proven facts about HTTP or wire input.

The runtime model uses independent maps/sets and compares every generated step,
snapshots, effects and pending deliveries. It also tests *exact* Close/list effect
sets and list ordering; those complete lifecycle-effect sets are not separately
claimed as formal postconditions. Full peer-list soundness/completeness and the
assignment-first guarantee are formally checked. Tests cover boundary IDs,
unknown/missing/stale operations, historical UUID collisions, self-routing,
revocation and quota exhaustion. Token tests use an independent u128 rational
model and explicit times, with no sleeps.

`python3 tools/check_p2p_mutations.py` copies the real package, compiles and runs
an executable wrong-behavior witness, then requires a named proof failure. Parser,
compiler, unsupported-code failures and timeouts do not count. It records source
hashes, pins, commands, exit codes and complete diagnostics under
`reports/p2p-mutations-*`; production-source hashes must remain unchanged.

See [negative controls and validation](p2p-core-mutations.md) for the control
matrix and fresh command results. Negative controls cover foreign/incomplete snapshots, UUID collision, stale
callbacks, revoked auth replay, retained revoked peers, foreign-user revocation,
foreign/incomplete routing, stale delivery admission, assignment ordering,
quota off-by-one, configured-rate substitution and token undercharge.

Trusted base remains Verus/SMT, vstd collection/arithmetic specifications, compiler,
stdlib and execution platform. Network close, fair delivery, database state,
auth-to-core serialization, timer execution and WebRTC behavior are not proved.
