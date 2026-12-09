# Executable STOMP codec evaluation

Run 2026-12-05 on rustc 1.100.0 (0ef1bc386,2026-11-09), aarch64-apple-darwin.
Published `stomp-parser =0.8.0` and `iridium-stomp =0.6.0` were downloaded, built
and executed. Findings concern these pinned versions, not all future releases.

## Client requirements and sources

At source pin 2f027d88b2a6b4f77d2b100840072df17343d3d8, desktop client.py advertises
VERSIONS 1.0,1.1 and heart-beat 0,20000; frame.py uses UTF-8 byte lengths and opaque
binary bodies. Mobile uses stompjs with v12/v11/v10.stomp and transport chunking.
API.md requires authenticated cookies, CONNECT/CONNECTED/SUBSCRIBE, partial/multiple
frames, legacy echo and Unicode preservation. Supporting 1.2 alone is insufficient.
Binary framing is separate from application CCB1 delivery.

Primary references: [STOMP 1.0](https://stomp.github.io/stomp-specification-1.0.html),
[1.1](https://stomp.github.io/stomp-specification-1.1.html),
[1.2](https://stomp.github.io/stomp-specification-1.2.html), registry sources and
[stomp-parser](https://github.com/herblet/stomp-parser)/[iridium-stomp](https://github.com/iridiumdesign/iridium-stomp).
In 1.1 `\r` is invalid; 1.2 defines it; 1.0 uses literal backslashes.
CONNECT/CONNECTED are unescaped, duplicate headers use first value and lengths count bytes.

## Reproduction

The isolated probe workspace does not add candidates to server dependencies:

```sh
cargo run --manifest-path tools/stomp-codec-probe/Cargo.toml --locked
cargo fmt --manifest-path tools/stomp-codec-probe/Cargo.toml -- --check
cargo clippy --manifest-path tools/stomp-codec-probe/Cargo.toml --locked -- -D warnings
```

All exited 0. [Saved output](../tools/stomp-codec-probe/results.txt) covers 34 independent
wire fixtures, 64 two-part splits of two NUL/non-UTF-8 frames, and both encoders.
ERROR matrix rows are observed candidate behavior, not build failures. Negotiation
belongs to the adapter; accepting accept-version 9.9 as frame data is not itself a codec bug.

## Observations

| Case | stomp-parser 0.8.0 | iridium-stomp0.6.0 |
| --- | --- | --- |
| CONNECT 1.0 without newer headers |Rejects; requires host/version|Parses|
| CONNECT 1.1/1.2 |Parses|Parses|
| CONNECT literal backslash |Preserves|Incorrectly unescapes|
| CONNECT literal colon |Rejects|Parses|
| LF/full CRLF |Both parse|LF only; rejects CRLF|
| 1.2 escapes |Parses|Parses|
| Literal 1.0 / invalid 1.1 backslash-r |No version-aware mode|No version-aware mode|
| Duplicate destination |Last, incorrect|Ordered; first getter possible|
| Partial frame |Complete-frame API returns error|Incomplete|
| Two coalesced frames |Second enters first body|Frame plus remaining buffer|
| UTF-8 byte length / NUL / non-UTF-8 |Preserves body|Preserves body|
| Incorrect content-length |Ignored; accepted|Rejected|
| NUL without length |Embedded NUL retained in body|First NUL terminates|
| LF/CRLF heartbeat |No stream item|Both accepted|
| Invalid escape/header UTF-8/negative or overflowing length |Rejected|Rejected|
| Different-case Content-Length |Custom header|Incorrectly affects framing|
| Empty custom-header value |Rejected|Accepted|
| No command, only x-NUL |Rejected|Accepts empty command|
| DISCONNECT without receipt |Rejected|Accepted|
| Complete/incomplete input cap |No configurable stream budget|max-frame works|
| Encoder |Colon not escaped; NUL body lacks required length|Incorrect CONNECTED escaping|

A scanner around stomp-parser would have to rediscover frame boundaries, validate
lengths, handle heartbeat/first headers and rewrite CONNECT/1.0: most framing would
already be custom. Post-decode validation cannot recover the missing correct boundary.
Iridium is closer and passes 64 splits, but CRLF, raw CONNECT headers, versioned
escapes and case-sensitive lengths require parallel parsing/recovery of lost data.
Forking its parser/client infrastructure would not be a small adapter. upwell-axum
was not executed: an additional broker/router did not fit the existing Core.

## Decision and limits

The bounded byte codec in [stomp.rs](../server/src/stomp.rs) is outside Verus.
It supports highest-common 1.0/1.1/1.2 (missing version=>1.0), LF/CRLF, versioned
escapes, first headers, partial/coalesced frames, lengths, binary bodies and heartbeats.
CRLF in 1.0/1.1 is an explicit extension; internal literal CR remains valid, but a
trailing CR before LF is treated as line ending. Old-version encoder rejects that
ambiguous value; 1.2 escapes it. Command recognition does not imply application support.

SUBSCRIBE 1.0 body is decoded then ignored; 1.1/1.2 reject it. Initial CONNECT/STOMP
headers are validated after determining version; unsupported proposals reach the
adapter so both commands return ERROR with supported versions.

Decoder::new caps pending wire bytes and each frame; header lines 8192 bytes including
ending, 128 headers. Invalid input closes/clears decoder. Declared length uses checked
arithmetic before waiting for body. The adapter feeds capacity-sized chunks and drains
between them, permitting aggregates of small frames above the single-frame cap.
Incremental scanning avoids rescanning the full body per byte. Logical caps do not
bound allocator/transport/temporary RSS. Bodies are copied into standalone immutable
Bytes so small frames do not retain a huge aggregate. Encoding allocates a frame
and writes actual byte length; Bytes does not eliminate all copying.

```sh
cargo test --bin clipcascade-rs stomp:: --locked
```

Independent review recorded 13 passing tests:10 deterministic and three properties
of 256 cases (opaque bytes/arbitrary splits/multiple frames, representable round trips,
and arbitrary invalid streams checking bounds/no panic). Literal fixtures do not
rely on the encoder. The full probe/fmt/Clippy rerun matched saved output; local
logs are `reports/review-codec-*`. Network tests separately cover actual adapters;
codec properties do not prove async transport.
