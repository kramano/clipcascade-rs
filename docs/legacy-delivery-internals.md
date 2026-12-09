# Legacy delivery adapter: budgets and revocation

This records the original legacy boundary; [P2S extensions](p2s-extensions.md)
reuse the writer/owner with separately documented proofs/tests. `delivery.rs`
executes Core effects, while `auth.rs` owns mutations. Writers do not keep a
second recipient-policy implementation.

## Identity and ownership

Before upgrade, Backend::open_socket takes authenticated LoginId, rechecks it,
registers pending transport and returns opaque SocketHandle. Pre-CONNECT upgrades
are revocable. connect_socket rechecks before creating Core key/options. Clients
cannot provide trusted Core/user identities. Socket IDs never repeat within an
owner, and `Sender::same_channel` rejects foreign-Backend handles even when numeric
IDs match. STOMP `socket-N` is informational and instance-local.

Each subscription installation gets a monotonic internal ID. Active duplicate
external ID is idempotent; unsubscribe/resubscribe gets fresh identity. Pending
MESSAGEs stay bound to the old installation. Core's connection effect expands to
one frame per active subscription with its external ID.

MessageIds are monotonic and each Delivery holds immutable Bytes directly, avoiding
mutable ID-to-payload reuse. Recipients/subscriptions share body allocation, but
STOMP/WebSocket frame encoding can still allocate/copy.

## Queue accounting

| Scope | Messages | Retained bytes |
| --- | ---: | ---: |
| Connection |64|4 MiB|
| Account across all logins |256|16 MiB|
| Process/Backend |4096|64 MiB|

Permits include the dequeued in-flight frame through flush/cancellation. Control
frames use the same budgets. MESSAGE charge is body length +2×external subscription
ID length +256 framing bytes; encoded control frames charge full length. Shared
bodies are charged per pending frame, conservatively rather than as an RSS estimate.
The double-ID term covers escaping; ID is capped at 256 bytes.

These are outbound retained-message limits, not process memory limits. Input buffers,
JSON parsing, temporary encoding, transport buffers, channel structures, allocator
overhead and Core history are separate. At most 1024 sockets/Backend and 64/account,
including pre-CONNECT, with 64 clipboard subscriptions/socket. These caps do not
compact append-only identity history.

Any budget overflow closes the recipient whose enqueue failed. It does not choose
the globally slowest client, wait for capacity or replace a queued body. Other
recipients proceed without network waits. Account budgets survive while old closed
writers retain permits, preventing reconnect from resetting them.

## Admission boundary

1. Writer awaits Sink::poll_ready outside the gate.
2. Owner checks both logins, delivery_is_current and subscription installation,
   then issues a one-use revision ticket.
3. Under the short synchronous gate, writer checks revision and both deadlines,
   then calls start_send; changed revision requires fresh owner validation.
4. Flush runs outside the gate, in that connection's writer.

Connect/subscribe/unsubscribe/disconnect/revoke mutate Core and revision under the
same gate. Thus a pre-revoke ticket cannot authorize a post-revoke new start_send.
After logout/password-change acknowledgment, revoked sender or recipient cannot
admit a new frame. Socket activity/heartbeats and inspecting an old message do not
extend HTTP TTL.

Admission is sink acceptance; for Axum SplitSink it may be an internal slot before
TCP transmission. A frame admitted before revoke may flush afterward. No promise
is made that clients see no bytes after the HTTP response.

Close/revoke uses priority watch, not the data-queue tail. Ready/flush waits select
it first and drop a stalled transport without waiting for close handshake. Writer's
absolute 10-second operation timeout includes ready, admission retries and flush;
it is not Java/Tomcat's no-progress timeout.

Cancellation releases current frame, queue and permits. Last-handle RAII signals
close/disconnect; a full mailbox is handled by owner reap. The 60-second sweep also
reaps canceled open replies before RAII creation. Fully idle expiry waits for sweep
and owner progress; admission is already prohibited at deadline. Shutdown forbids
new upgrades and closes all registered sockets, including pre-CONNECT, before
finishing HTTP/auth lifecycle.

## Executable boundary tests

```sh
cargo test --workspace --locked delivery::tests
```

Real owner/Core/queues/run_writer use a controlled Sink that pauses ready/flush
and resumes via explicit events. Covered: pre-CONNECT revoke and late CONNECT;
ticket before revoke/start after; sender/recipient revoke; ready/flush stalls;
writer cancellation; count/byte overflow; a fast recipient surviving a slow one;
in-flight permits; resubscribe identity and stale generations; shared immutable
body across subscriptions; reconnect account budget; account/process limits;
foreign Backend handles; sender expiry and ticket-to-start deadline; shutdown
rejecting late upgrades.

A separate real futures_util::SplitSink test resumes inner poll_ready after sender
revoke: the already admitted slot reaches transport, the next unadmitted sender
frame is dropped, and the live recipient receives a control barrier. It demonstrates
admission versus physical transmission, not cancellation of another connection's
already admitted frame. These controlled tests complement Core proofs; they are
not formal verification of Tokio, WebSocket, sink libraries or the entire network.
