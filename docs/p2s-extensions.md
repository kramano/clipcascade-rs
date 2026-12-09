# Capabilities, recipient updates and targeted P2S delivery

Contract recorded before implementation on 2026-12-05; [validation](p2s-validation.md)
records executed checks separately. Sources: pinned Java P2SDeliveryService,
BinaryClipboardController, STOMP configuration, mobile RelayRecipients.js/BinaryProtocol.js
and desktop relay code. Source and release-JAR pins are independent.

## Capability declaration and readiness

CONNECT/STOMP uses the first native-header value. Names/values are case-sensitive:

| Header | Enabling value | Default/other values |
| --- | --- | --- |
| x-clipcascade-binary |ccb1|binary=false|
| x-clipcascade-recipient-updates |1|updates=false|
| x-clipcascade-no-self-echo |true|echo enabled|
| x-clipcascade-receive-limit |1–16 ASCII digits, 0..2^53−1|unlimited; literal unlimited also means no finite limit|

Capabilities are immutable per connection. Existing STOMP 1.0/1.1/1.2 rules remain.
Unknown capability gives no permissions. Binary declaration is not readiness:
receivers need a valid login and active current-generation clipboard subscription.
Sending does not require the sender's own subscription. External identity denotes
one connection, not a user/login, and is not reused after reconnect.

## Discovery and updates

Authenticated GET `/clipbinary/recipients`, Cache-Control:no-store, returns
`{"format":"ccb1","recipients":[{"id":"…","binary":true}]}`. Only ready connections
of the authenticated user appear, including own connections. Order is unspecified;
a ready legacy recipient may have binary=false. A snapshot is not future authorization.

Intentional deviation: Java HTTP discovery lists connected but unsubscribed sessions
as binary=false, whereas its updates omit them. Rust applies the same readiness rule
to both; a separate regression records this without weakening shared tests.

Updates are JSON MESSAGEs on clipboard subscriptions:
`{"_cc_control":"relay-recipients","version":1,"epoch":"…","revision":N,"format":"ccb1","recipients":[{"id":"…","binary":true}]}`.
Only subscribed updates=1 connections receive them, independently of binary capability.
Epoch distinguishes server instances; revision increases within epoch. Full snapshots
follow subscription changes, disconnect/reconnect and revocation. An unsubscribed
connection does not change the ready set. Nominal refresh is 20s when owner progresses;
missed ticks do not accumulate and no real-time bound is claimed. Installation precedes
first update; each STOMP subscription gets its own MESSAGE.

Owner serializes changes. Updates share bounded writer/message/byte accounting with
clipboard; revoke uses separate close signaling. Admission rechecks installation,
authorization and snapshot freshness. Stale snapshots may be discarded for a later
full snapshot. Publish uses current Core regardless of client-known revision.
Already admitted frames may arrive after revoke.

## Addressing and policy

`x-clipcascade-recipients` contains 1–256 comma-separated nonempty IDs, each
`[A-Za-z0-9_-]{1,128}`, total<=32768 ASCII bytes. Duplicates do not duplicate delivery.
Only binary=ccb1 senders may use it. CCB1 requires it; JSON without it is legacy.
Foreign/unknown/stale identities confer no access. After ID resolution Core checks
full generation key, owner, logins, readiness, capabilities and size; adapter does
not choose recipients independently.

| Kind | Recipients | Echo | Receive limit |
| --- | --- | --- | --- |
| Legacy JSON |Ready same-user connections|Unless no-self-echo|Others only; echo exempt|
| Targeted JSON |Explicit ready same-user connections, including legacy|Sender must be requested and allow echo|Others only; echo exempt|
| CCB1 |Explicit ready same-user binary connections|Never|Inclusive declared-size comparison|

Targeted JSON preserves legacy envelope normalization. Only integral 0..2^53−1
contentSizeBytes activates size filtering; absent/invalid means unknown. Effects bind
immutable bytes, message ID, both keys/logins and installation, rechecked before write.

## CCB1 framing

SEND `/app/clipbinary` requires exact byte content-length covering prefix, envelope
and payload, excluding final STOMP NUL. Embedded body NUL cannot substitute for it.

1. Magic bytes 43 43 42 31 (CCB1).
2. Four-byte big-endian UTF-8 JSON-envelope length.
3. Envelope<=65536 bytes, wholly within the accepted body.
4. Remaining opaque payload; empty/NUL/non-UTF-8 allowed.

Envelope must be an object with type exactly text/image/files, encrypted boolean,
and integral metadata.contentSizeBytes 0..2^53−1. Fragmented relay is forbidden
when metadata.isFragmented has true Jackson asBoolean semantics. Additional fields
are allowed. Original envelope/payload bytes are relayed unchanged with
application/octet-stream; no clipboard decoding or server encryption.

Declared content size describes original client contents, not envelope/payload/wire
length, and cannot be verified from ciphertext. Separate transport limits bound
actual bytes (2×configuredMiB, 16 MiB hard cap); writer bounds queues. Claimed lengths
do not cause unbounded allocations. Truncated/overflowing/invalid/oversized frames
are not delivered. Exactly one UTF-8 JSON object must occupy the declared envelope;
bytes beyond that boundary are opaque payload.

## Evidence boundary

Real Core/selector proofs establish soundness/completeness, isolation, capabilities,
readiness/targets/limits, uniqueness, generations and revocation. Parsers, external-ID
translation, clocks, HTTP sessions, queues and writers have separate runtime/property/
network checks. Neither finite negative observations nor Core proofs establish the
whole server or recall bytes after start_send.
