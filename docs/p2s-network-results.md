# Extended P2S network results

Original implementation results before independent review; later CCB1 fixes and
new full runs are in [review](p2s-review.md). Executed 2026-12-05 with disposable
Java/Rust, SQLite/H2 and synthetic accounts under p2s-memory-sessions: P2S,
in-memory sessions, 1 MiB base/2 MiB transport limit. CONNECTED and ready subscription
are distinct. Shared pytest imports neither server.

## Shared scenarios

Original 51 HTTP, 58 legacy and 11 extended cases retained their assertions. New
`test_extended.py` added 78 cases:198 network plus 67 harness=265 in all.
Coverage includes authenticated/no-store/empty/ready/isolated discovery; exact
capability defaults and first duplicate headers across 1.0/1.1/1.2; no unexpected
updates; full snapshots, unique IDs/epoch/revision, lifecycle and periodic refresh;
legacy targets, foreign/unknown/duplicate targets, sender inclusion/opt-out/echo limits;
missing capability, required CCB1 targets, invalid lists, 256 repeated targets and
independent 32768-byte/count boundaries; exact/empty/NUL/non-UTF-8 payloads, Unicode,
extra fields, frame splits/series; absent/invalid/zero/inclusive/unlimited/2^53−1
limits; malformed prefix/length/envelope/type/encrypted/size/fragmentation, truncated
and non-UTF-8 headers, 0xffffffff lengths, 65536/65537 envelopes and actual transport
overflow despite declared size 0; stale targets and sending without receive subscription.

Driver supports ordered duplicate headers and is checked against independent literal
wire fixtures. Snapshot confirms current readiness, not future authorization.
Negative windows last 0.5s; refresh requires an actual message within 25s, never mere
elapsed time.

## Commands and measurements

Both runners support all/extended/http/legacy and separate regressions; run harness
with `.venv/bin/python -m pytest tests/harness -q`. all includes contract+harness;
regressions are excluded. Runners check nonempty JUnit/no failures-errors-skips,
readiness, process exit and clean teardown. Full-suite timeout became 600s after a
259-case Java run took 267.57s; subsets remain 300s. No language-specific assertions,
xfail or hidden skips were added.

| Run | Result | Local JUnit |
| --- | --- | --- |
| Java original all |176 passed, 123.20s|reports/java-7jov_ewm/java.xml|
| Java first 66 new cases |66 passed, 120 deselected, 112.69s|reports/java-_wu2miqu/java.xml|
| Java intermediate 72 new |259 passed, 267.57s|reports/java-8oz7o5k4/java.xml|
| Java final all |265 passed, 264.15s|reports/java-whasqeb5/java.xml|
| Rust final all |265 passed, 248.84s|reports/rust-all-h3241en1/rust.xml|
| Harness |67 passed|standalone pytest|
| Java regressions |10 failed, 21.76s, exit 1|reports/java-q1h5vmer/java.xml|
| Rust regressions |10 passed, 7.05s, exit 0|reports/rust-regressions-9yacm9rs/rust.xml|

Successful runs exited 0 with no skips. Java: v3.5.1 JAR SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`, independently
pinned source 2f027d88b2a6b4f77d2b100840072df17343d3d8, Homebrew OpenJDK 25.0.2.
No reproducible-build claim. Metadata confirms stopped/clean/no forced kill and
SIGTERM 143. Python 3.9/LibreSSL 2.8.3 emitted unsuppressed urllib3 NotOpenSSLWarning;
these were loopback HTTP/WS checks, not TLS validation or Rust lint failures.

## Intentional Java deviations

Six prior STOMP regressions remain. Four new correct-behavior cases deliberately
fail Java rather than being skipped:

1. Discovery readiness: after CONNECTED but before SUBSCRIBE, Java HTTP returns
   id/binary:false although updates omit it and it cannot receive clipboard.
   Rust lists ready connections consistently, also after last unsubscribe.
   P2SDeliveryService.java:140–171 uses SimpUser.getSessions for HTTP and a separate
   subscribers set for updates.
2. Three CCB1 envelope cases: valid object plus another object, trailing garbage,
   or UTF-16+BOM. Java delivers all three because ObjectMapper.readTree over the
   declared length does not require full UTF-8 JSON consumption. Rust requires
   one UTF-8 object inside the declared envelope; following payload stays opaque.
   Desktop utils/binary_protocol.py:13–28 uses UTF-8 and json.loads over the entire
   header slice, supporting this client-compatible correction.

These are readiness/syntax defects, not a claim of Java authorization bypass.
Reference is unchanged; identical regression assertions remain visibly failing
under Java's separate command. Network evidence does not establish GUI encryption,
P2P, production deployment, arbitrary async schedules or recall of admitted bytes.
