# Legacy JSON P2S state and transitions

This is the original legacy-core contract. Current [extensions](p2s-extensions.md),
[proofs](p2s-verification.md) and [network execution](legacy-delivery-internals.md)
add capabilities/targeting/CCB1 without making a core effect equivalent to delivery.
`server/src/state.rs` owns logins, connections, subscriptions, commands and effects;
Cargo and Verus use identical executable bodies. Core reads no network, database
or clock, authenticates no credentials and parses no JSON/STOMP. MessageId refers
to an already normalized immutable body owned by the adapter.

## Identity and lifetime

| Type | Meaning |
| --- | --- |
| UserId(u64) | Internal principal identity supplied by trusted auth |
| AuthEventId(u64) | Globally unique successful-auth event; retries reuse the same ID |
| LoginId(usize) | Core-issued login-table index, distinct from cookie/auth-event ID |
| ConnectionId(usize) | Slot index, allocated using the next free ID |
| Generation(u64) | Increasing connection generation in a slot |
| ConnectionKey | Slot plus generation |
| SubscriptionId(u64) | One subscription installation, unique within the full key |
| MessageId(u64) | Adapter reference to immutable publication contents |

Append-only tables retain revoked logins, closed slots and removed subscriptions
so delayed events remain recognizable. Fields are private; views are read-only.
Historical active subscriptions mean no explicit unsubscribe, not present readiness:
readiness also requires the exact open generation and a valid login. Reconnect/revoke
need not rewrite old subscription rows.

New slots use table length, without skipped arbitrary indices. The adapter chooses
the initial generation and uses `ConnectionKey::successor` thereafter. At u64::MAX,
successor is None: allocate a new slot instead of wrapping. Exhaustion refuses
allocation; OOM/allocator abort is outside these guarantees. A replacement Core
must use a distinct namespace or terminate every old event/effect source. Removing
last live state does not permit forgetting identity history and accepting stale events.

## Commands and replay

| Operation | Transition/result |
| --- | --- |
| register_login(user, event) | New event creates valid login; same-user replay returns original ID without reversing revocation; cross-user replay conflicts |
| connect(login, key, options) | Valid login required; slot ownership fixed forever; lower generation stale, equal duplicate with unchanged options, higher replaces connection and closes previously open key |
| subscribe(key, id) | Installs ready clipboard subscription; duplicate ID does not duplicate; previously removed same key/ID does not reactivate |
| unsubscribe(key, id) | Removes only that exact-generation installation; missing/inactive is no-op |
| disconnect(key) | Closes exact current generation only; repeats/stale events cannot affect replacement |
| revoke_login(login) | Invalidates login and closes each open connection with Close effects |
| revoke_user(user) | Invalidates all registered user logins and closes their open connections |
| publish(sender, message, size) | Valid open sender: authoritative snapshot, selector and Deliver effects; no state mutation |

A slot cannot change login/user; a different login needs a new slot. Duplicate connect
does not reopen a closed key. Higher generations cannot revive revoked logins.
Revocation of missing entities creates nothing; repeated revoke does not close twice.

One active current-generation clipboard subscription is sufficient. Removing one
of several preserves readiness. Legitimate resubscribe uses a new internal ID;
the adapter may map a reused external STOMP ID to that new installation. Old
generation subscriptions never make a replacement ready.

Status values are Applied, Duplicate, Missing, Stale, Revoked, Conflict, Exhausted
and Closed. Subscribe/unsubscribe check missing slot, mismatched generation,
revoked login, then closed connection, in that order. Disconnect maps Closed to
Duplicate. Connect additionally checks login and immutable ownership; equal generation
is Duplicate even if closed. RevokeUser with no valid logins is Duplicate; absent
revoke_login is Missing. Invalid-sender publish returns no effects. Failed operations
are atomic no-ops. These are internal statuses, not wire responses.

## Publication and effects

Publish derives user, validity and no-self-echo from owned sender state; command
flags cannot forge them. Receive limit/opt-out are connect options. Declared normalized
content_size is not ciphertext/JSON/Base64 length and does not authenticate real size.
See [selector contract](legacy-recipient-selection.md).

Snapshot uniqueness/completeness come from Core, not arbitrary command promises.
The original snapshot covered all slots; the current per-user index preserves
relevant completeness without scanning other users. Unregistered external sockets
are outside the model.

Deliver records message/size and full sender/recipient keys and LoginIds.
`delivery_is_current` rechecks exact open generations, matching valid logins, same
user, current recipient subscription and delivery policy. Revoking/disconnecting
either endpoint or reconnecting either invalidates old effects. There is no executed-message
ledger, so repeated validity checks do not establish exactly-once.

Core readiness is current: removing the last subscription invalidates an effect;
a new internal subscription in the same generation can make connection-level policy
valid again. The adapter additionally binds frames to the original STOMP installation.
Close contains the old full key and must never close its replacement.

The adapter must atomically coordinate validity with write admission against state
changes. A check followed by an unguarded write is insufficient. Already admitted
bytes cannot be revoked. Queue policy, effect deduplication, writer ordering,
eventual close and fairness are not established by these synchronous contracts.

## Authentication trust boundary

Only trusted application commands may invoke Core. Numeric IDs are not credentials
or unforgeable capabilities. The auth layer checks credentials/session and binds
principal, LoginId and ConnectionKey; clients cannot select these via JSON/STOMP.
AuthEventId must remain stable for retry and globally unique for fresh authentication,
without reuse on exhaustion. Core remembers seen event/user/login associations.

Core has no credential version or password check. Auth must serialize successful
verification/registration against revoke_user: a pre-barrier credential result
cannot register a fresh event afterward without revalidation. The HTTP adapter
uses SQLite account ID/credential_version, verifies Argon2 outside the owner, then
rechecks account/version/enabled before register_login. Durable password change/delete
precede synchronous revoke and acknowledgment. Owner awaits local SQLite only;
accepted mutations survive HTTP cancellation. See [HTTP/auth](http-auth.md).

Replaying an already revoked event is intrinsically safe: it returns its old invalid
login. A truly new event is accepted on the trusted claim of fresh authentication.
Logout/expiry/password change/deletion explicitly revoke. Cookies/stores remain
outside Core; persistent sessions and multi-process coordination are unsupported.
MessageId must refer to one immutable body while effects remain possible.

## Java source observations

Source commit: `2f027d88b2a6b4f77d2b100840072df17343d3d8`; JAR independently pinned.
Paths below are under the pinned backend `com/acme/clipcascade/` package.

| Observed rule | Source |
| --- | --- |
| Authenticated Principal determines user | controller/ClipCascadeController.java:181–202 |
| Logout closes only that login's sockets | config/SecurityConfiguration.java:86–99; service/LiveWebSocketService.java:75–78 |
| User revoke invalidates all logins/sockets | service/SessionService.java:63–89; LiveWebSocketService.java:68–72 |
| Password change revokes all logins | service/FacadeUserService.java:114–128 |
| Subscription set loses readiness only at last removal | service/P2SDeliveryService.java:107–131 |
| Broker installation precedes readiness | config/StompWebSocketConfig.java:84–95 |
| Close prevents late subscription resurrection | service/P2SDeliveryService.java:94–98,107–113 |
| Echo/opt-out and limit exemption | service/P2SDeliveryService.java:218–250 |

Java distributes state across sessions/transports/Spring registry/broker.
LiveWebSocketService:39–48 rechecks post-upgrade login only for JDBC sessions;
P2SDeliveryService.send does not reread every HTTP login. Rust's explicit serialized
boundary does not prove identical Java concurrent outcomes. Shared HTTP session
tests and separate WebSocket cases remain language-independent. Core proofs/tests
alone are not a full-profile network pass.
