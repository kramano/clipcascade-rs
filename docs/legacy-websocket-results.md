# Completed legacy WebSocket stage: original results

This is the implementation report; [independent review](legacy-websocket-review.md)
records later fixes, reruns and local integration. On 2026-12-05, branch
codex/legacy-stomp-delivery started from clean main 8c235e27a0a9fb0adf00857173ee330084d26738,
using aarch64-apple-darwin, Rust 1.100.0 and Verus 0.2026.11.29.f823b28. At report time
there was no merge/push. Java reference and state.rs/recipients.rs were unchanged.
See [contract](legacy-websocket.md), [budgets](legacy-delivery-internals.md) and
[codec experiment](stomp-codec-evaluation.md).

## Network/HTTP results

| Runner/suite | Result | Local JUnit |
| --- | --- | --- |
| Java all |173 passed:58 legacy+51 HTTP+11old extended+53 harness|reports/java-jwqyquu6/java.xml|
| Rust legacy |58 passed, 62 deselected|reports/rust-legacy-z8f46gdb/rust.xml|
| Rust http |51 passed, 69 deselected|reports/rust-http-u_0y4bqi/rust.xml|
| Rust regressions |2 passed|reports/rust-regressions-o28ouwgh/rust.xml|
| Java regressions |2 failed; negotiation defects|reports/java-tm5jgwlo/java.xml|

Identical assertions ran on both languages without server imports/database reads.
Legacy coverage includes versions/highest-common, LF/CRLF, lengths/duplicate headers,
partial/multiple frames/escapes, heartbeat/order, echo/limits/metadata, multiple
logins/subscriptions, isolation, forbidden destinations/spoofed identity and
logout/password/delete/pre-upgrade revocation. Probe exchanges establish readiness
without updates; negative windows 0.5s and positive heartbeat deadline 45s are finite.
Original extended assertions remained and passed Java; Rust all was not claimed yet.

Successful pytest runs had no failures/errors/skips. Rust exited 0, JVM deliberate
SIGTERM 143, clean shutdown/no forced kill; temporary DB/secrets were removed.
Metadata records binary/settings/lifecycle. Java all already included all 51 HTTP cases.
Final Rust binary SHA-256:
`8dc063f434a695c6c47d4fe7b93894663b273c445c5bdd7d511d44fcc9ce73e5`;
lockfile `7ece66b595f34d6bd7d2061bb751f515e05e800fd8f8729ea28dd63649589eb5`.
Runs used bf0bcd2 plus dirty implementation; per-file hashes in
`reports/legacy-websocket-validation/summary.json` map evidence to the later commit.
Java v3.5.1 JAR hash 9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5,
OpenJDK 25.0.2 and source 2f027d88b2a6b4f77d2b100840072df17343d3d8 are independent pins.

## Negotiation deviations

[STOMP negotiation](https://stomp.github.io/stomp-specification-1.2.html#Protocol_Negotiation)
requires missing-version fallback 1.0 and ERROR/close with no shared version.
Java answered explicit 1.0 but stayed silent for missing header and 9.9. Direct
ws.recv_data reproduced this without the test parser, observing 6s each:
`reports/java-negotiation-raw.json` and neighboring script/log. Regression deadlines
are 5s; correct assertions pass Rust and fail Java, without xfail/skip or an expectation
of silence. Internal Spring cause was neither patched nor inferred from one log.
This establishes bounded-contract failure, not eternal absence of an answer.

## Runtime, quality and lifecycle

Workspace tests 80 passed:20 core, 13auth, 9 Router, 21 delivery, 9 codec, 4 envelope, 4WebSocket.
Harness 53, lifecycle 6 (active/pre-CONNECT shutdown/stalled body), independent SHA3
vectors 3. Cargo check/build/fmt/Clippy(-D warnings) and diff-check exited 0 without
lint suppressions. Codec:6 scenarios plus 3 properties×256, independent literal bytes,
partitions/lengths/Unicode/NUL/invalid streams and buffer bounds. Legacy properties remain.

Delivery tests use actual owner/Core/queues/run_writer with a controlled Sink:
ticket/revoke ordering, ready/flush stalls, both endpoints' revoke/expiry, cancel,
count/byte/user/process budgets, resubscribe identity, namespaces and immutable
bodies. Two writers demonstrate 65 ordered fast-recipient frames despite slow-peer
overflow, then another frame after its close. No random-sleep race evidence.

Implementation review fixed budget reset on reconnect with old permits, foreign
Backend handles, expired tickets, canceled upgrade cleanup, heartbeat extending HTTP
TTL and serde_json number-tag-like metadata objects. Raw values preserve type/large
numbers; these were Rust defects, not accusations against Java. Logs/aggregated XML
are in reports/legacy-websocket-validation. Unsuppressed Python LibreSSL warning
applies to the loopback environment, not TLS validation.

## Proofs and scope

Verus 66/0; selector 2/2 and state 5/5 mutation witnesses/intended proof rejections:
`reports/verus-mutations-b4_8ei4k/summary.json`,
`reports/state-mutations-675tybej/summary.json`. Core hashes stayed unchanged;
no cfg body substitution/external_body/proved copy. Later TTL fixes were in binary
network/auth code. Proofs exclude HTTP/SQLite/Tokio/codecs/queues/transport; tests
cover admission separately.

Legacy subset supports auto ACK/receipts, not manual ACK/transactions/durability/
exactly-once. New admission stops at revoke; admitted bytes may arrive later.
Writer timeout 10s is absolute, unlike Java progress timeout. Queue limits are not
RSS limits; history remains append-only; idle expiry may wait 60s sweep but cannot
admit writes. Default origins=* is retained. Extended P2S, P2P, durable sessions,
full administration/signup/migration, stock GUI/TLS/load/production claims were
outside this stage. No required stage checks remained blocked; Java failures stay visible.

Local commits: bf0bcd2 codec experiment, fbff928 implementation/tests/docs,
then a separate report commit prepared for review.
