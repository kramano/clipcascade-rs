# Capabilities, updates, targeted JSON and CCB1: stage results

2026-12-05, codex/p2s-targeted-ccb1 from clean main
`a270a5afb1db95c440bab81888bb1fe1bc26bec6`. Contract-first commit 210c831 preceded
Core/proof, network, shared-test and report commits. This report preceded merge/push;
[independent review](p2s-review.md) records later integration and checks.

## Implemented path

Discovery/capabilities use valid login and real Core. Current-generation subscription
establishes readiness; capability alone does not. Core selects targeted JSON/CCB1,
peers and update destinations. External IDs combine random instance namespace with
nonreused connection counter; possessing an ID gives no authority.

Targeted JSON permits legacy recipients with echo/limits. CCB1 excludes sender,
requires both binary capabilities, explicit targets and declared size. Bounded
parsing is followed by unchanged byte relay, without clipboard decoding/encryption.
[Wire contract](p2s-extensions.md).

Opt-in updates are full snapshots after transitions and nominal 20s refresh. They
share count/byte permits with clipboard. Admission rechecks revision, installation
and Core token; ticket deadline is no later than the earliest listed peer's authorization.
All delivery kinds use the same writer/revision gate around synchronous start_send,
without network waits under gate. Queued frames require fresh admission; admitted
frames may arrive after revoke.

## Shared network results

[Detailed report](p2s-network-results.md):198 network cases (51 HTTP+58 legacy+11old
extended+78new) plus 67 harness. Correct-behavior Java regressions are separate.

| Run | Result | Local report |
| --- | --- | --- |
| Java all |265 passed, 0 skips, 264.15s, exit 0|reports/java-whasqeb5/java.xml|
| Rust all |265 passed, 0 skips, 248.84s, exit 0|reports/rust-all-h3241en1/rust.xml|
| Rust regressions |10 passed, exit 0|reports/rust-regressions-9yacm9rs/rust.xml|
| Java regressions |10expected failures, exit 1|reports/java-q1h5vmer/java.xml|

Runners retain JUnit/binary or JAR hashes/settings/HEAD/dirty flag and verify lifecycle.
Only all timeout increased 300→600s after measured 267.57s intermediate run. Code was
stable during final checks, with commits afterward: implementation/tests 8b2904b,
Core f1b81c6, network bc10b9c. Evidence corresponds to file hashes, not merely the
historical HEAD in dirty-run metadata.

## Runtime, quality and lifecycle

Cargo check/build/fmt/Clippy(-D warnings)/diff-check exited 0. Workspace tests:
114 passed (90 binary, 13 selector, 7 state, 4extensions), none ignored. Harness 67,
lifecycle 6 (including active/pre-CONNECT shutdown and stalled HTTP body), independent
SHA3 vectors 3. Logs/source hashes: `reports/p2s-extension-validation/summary.json`.

Two CCB1 properties use 512 cases each for arbitrary bytes/claimed lengths and
independently serialized envelopes/payloads. A stock desktop constant vector,
boundary/error assertions and shared network fixtures supplement round trips;
server needs no CCB1 encoder because it preserves bytes.

The independent extension model runs 192 sequences of 1–99 commands with saved
snapshots/effects, capabilities, subscriptions, targeting, generations and revoke.
Twelve controlled writer tests cover both new kinds, queued/in-flight frames,
logout/password/delete, resubscribe, stale snapshots, multiple logins, overflow,
cancel and shutdown. Sink/channel barriers control order; TTL uses paused time.
Removing minimum-peer-deadline check broke the expiry regression in
`reports/writer-expiry-mutation-5m5d06dh/`.

Early network failures exposed resolver mismatch with namespace IDs and an unnecessary
update on unsubscribed CONNECT; final full runs verified fixes. Only recipient-header
line limit grew 8 KiB→32768 bytes to match the contract. Oversized transport can close
before client send completes; tests require rejection/no delivery/other-client survival.

## Verus and negative controls

Pinned Rust 1.100.0/Verus 0.2026.11.29.f823b28 on aarch64-apple-darwin:
93 verified, 0 errors with --no-cheating and shared executable bodies.

| Runner | Result | Report |
| --- | --- | --- |
| check_verus_mutations.py |2/2|reports/verus-mutations-g2um7db1/summary.json|
| check_state_mutations.py |5/5|reports/state-mutations-8eip0554/summary.json|
| check_extended_mutations.py |13/13|reports/extended-mutations-3qfkgadm/summary.json|

Each new witness exited 0; intended obligation failed with 92 verified/1 error, exit 1.
Compilation/timeouts/unrelated failures do not count; source hashes remained unchanged.
[Properties](p2s-verification.md) include selection soundness/completeness, isolation,
capabilities/readiness/full-generation targets/limits/uniqueness, invariants and
currentness. Core ensures snapshot uniqueness; adapter binds bytes to exact
SubscriptionId and snapshot revision/deadline.

## Deviations and limits

Six previous STOMP regressions plus ready-only discovery and three malformed CCB1
cases (trailing JSON, garbage, UTF-16+BOM) intentionally differ from Java; reference
is unchanged. Parsers/HTTP/SQL/Argon2/clocks/serialization/async writer are tested,
not formally proved. Negative network window is 0.5s; no guaranteed delivery under
overflow/disconnect or recall of admitted bytes.

Limits:1024process/64user sockets, 64 subscriptions/socket; queue messages 64/256/4096
and bytes 4/16/64 MiB per connection/user/process, held through flush. These are not
RSS limits; history is append-only. P2P, durable sessions, stock-client full E2E,
benchmarks and production readiness were outside this stage; later reports have
separate scope/evidence.
