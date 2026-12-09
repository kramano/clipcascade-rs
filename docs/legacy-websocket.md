# Authorized legacy WebSocket/STOMP

This describes the original legacy subset. Current [extensions](p2s-extensions.md)
add capabilities, targeted JSON and CCB1; [extended validation](p2s-validation.md)
records their separate results. Legacy execution is HTTP login → `/clipsocket` →
CONNECT → SUBSCRIBE → JSON SEND → MESSAGE, including echo, multiple logins, limits
and revocation. Network adapters call the same Core/selector bodies checked by
Verus; controlled async and independent Java/Rust tests cover integration.

## Authentication and handshake

`GET /clipsocket` uses the HTTP JSESSIONID/axum-login principal. Missing/revoked
logins cannot upgrade. Owner rechecks login and registers transport **before**
upgrade, making pre-CONNECT sockets revocable. CONNECT rechecks again; failed/canceled
upgrade releases RAII registration. First CONNECT has a10-second input deadline;
heartbeats/partial frames do not extend it. This does not bound owner-mailbox waiting.

Client login/passcode/user_id/login_valid fields never establish identity.
`CLIPCASCADE_ALLOWED_ORIGINS` accepts exact comma-separated origins or default `*`,
matching the selected Java profile. Absent Origin is allowed for native clients.
No CONNECT-CSRF is required: pinned Java does not enable Spring WebSocket Security
and stock clients do not send it. HTTP mutations still require CSRF; Origin is not
a substitute for session authentication.

Socket traffic/server heartbeats do not extend HTTP login TTL; HTTP access does.
Tickets check deadlines at start_send. A fully idle expired transport may remain
until the next 60-second sweep if owner makes progress, but cannot admit new writes.

WebSocket subprotocol selects v12.stomp/v11.stomp/v10.stomp; omission is permitted.
Separate STOMP negotiation chooses highest common 1.2/1.1/1.0, defaults to 1.0 when
accept-version is absent, and sends ERROR with supported versions if none match.
CONNECTED carries version, informational session ID and heartbeat advertisement.

## Protocol subset

The [codec evaluation](stomp-codec-evaluation.md) explains the bounded byte codec.
It handles partial/coalesced frames, LF/CRLF, first duplicate header, byte lengths,
NUL/non-UTF-8 bodies and version-specific escapes. In 1.0 backslashes are literal;
1.1 supports `\\`, `\n`, `\c`; 1.2 adds `\r`. CONNECT/CONNECTED headers are literal.
Invalid escapes fail. Internal raw CR is preserved in 1.0/1.1. CRLF is an explicit
old-version extension: a trailing CR before LF is a line ending; old-version encoding
rejects trailing-CR values rather than silently losing them. Binary framing alone
does not establish CCB1 application support.

| Command | Legacy behavior |
| --- | --- |
| CONNECT/STOMP | One successful negotiation per transport; immutable options |
| SUBSCRIBE | `/user/queue/cliptext` only, ack:auto; one MESSAGE per active subscription |
| UNSUBSCRIBE | Removes exact installation; reused external ID gets fresh internal identity |
| SEND | `/app/cliptext`, legacy JSON without transactions; targeting is documented separately |
| DISCONNECT | Requested RECEIPT before close, otherwise close |
| RECEIPT | Successful SEND/SUBSCRIBE/UNSUBSCRIBE admission, not recipient acknowledgment |
| Heartbeat | Incoming LF/CRLF accepted; outgoing at least 20s if requested; no incoming requirement |
| ACK/NACK, BEGIN/COMMIT/ABORT | Unsupported: ERROR and close |

In 1.0, absent subscription ID uses destination identity and SUBSCRIBE body is ignored;
1.1/1.2 require ID and forbid that body. Repeating an active ID is idempotent.
Destination checks precede routing: raw queues, named-user paths, topics and foreign
queues are not authorized. Rust errors/closes for invalid commands; Java sometimes
only logs denial. Shared tests require isolation, not an identical forbidden-destination
error shape. This is not a full broker: no manual ACK, transactions, durable queues,
redelivery or exactly-once.

## Legacy envelope

Payload is string/null; type is string/null with absent/null default `text`;
metadata is object/null. Unknown top-level fields are dropped. Empty strings,
Unicode/NUL survive. Metadata uses raw JSON values, preserving big integers and
ordinary objects that resemble serde_json internal tags. Nonstring payload/type
are rejected; arbitrary scalar coercion is outside the client contract.

[Normalization](legacy-recipient-selection.md) uses integer 0..2^53−1 for declared
content size/finite receive limit; unknown size does not filter, and sender echo
is exempt from its limit. Exact `true` enables opt-out. The server does not verify
declared plaintext size. The adapter does not duplicate recipient selection.

Owner allocates monotonic MessageIds; each delivery directly retains immutable Bytes,
not a mutable ID lookup. Backend validates handles against its own channel, so
matching numeric IDs from another Core cannot cross namespaces.

## Writers, limits and revocation

[Delivery internals](legacy-delivery-internals.md) specifies count/byte budgets
per connection/user/process. One ordered writer owns the sink. Overflow closes
the connection whose enqueue failed, without latest-value replacement or network
wait in Core. Close/revoke bypass data queues via watch.

A one-use revision ticket from delivery_is_current is rechecked under a short gate
at synchronous start_send; admission-changing transitions invalidate tickets under
that gate. After a completed revoke response, no new write can be admitted through
the revoked sender/recipient. Previously admitted frames/bytes may arrive later.
poll_ready/flush run outside the gate; socket revocation cancels its own waiting
writer. Sender revocation does not undo another recipient's admitted flush. Axum
SplitSink admission means acceptance into a sink slot, not an actual TCP write.

Wire limit is min(2×configured MiB, 16 MiB), default 2 MiB, independently for WebSocket
message/frame and accumulated STOMP frame. Limits:128 headers, header line 8 KiB,
subscription ID 256 bytes, 64 active subscriptions; HTTP body remains 64 KiB. A writer
operation has an absolute 10-second deadline covering ready/admission/flush, unlike
Java's progress-based stall timeout. A larger wire limit does not enlarge the 4 MiB
outbound connection budget; a single envelope plus framing can exceed it and close
the recipient. Parsing/transport buffers and Core history are outside queue budgets;
Bytes does not make the entire path zero-copy.

## Reproduction and limits

Run Cargo check/build/test/fmt/Clippy, both runners with `--suite legacy` and
`--suite http`, harness, lifecycle, SHA3 and Verus/mutations as listed in the README.
Legacy fixtures do not request updates: observable probe/echo or a no-self-echo
witness establishes readiness without arbitrary sleeps. Negative observations last
0.5s. Runners require clean exit, complete JUnit and secret/database cleanup.

The original stage did not claim Rust `--suite all`, extended P2S, stock-client E2E,
TLS/proxy, durable sessions, P2P, full administration/signup, migration, load/resource
or production readiness. Later reports establish their own coverage. Core history
remains append-only and queue limits are not total RSS limits. Verus does not prove
the async/network/library stack. See [original results](legacy-websocket-results.md)
and [independent review](legacy-websocket-review.md).
