# Independent WebSocket/STOMP and legacy JSON review

2026-12-05; complete production/dependency/probe/client/fixture/runner/test/doc diff.
Author reports were pointers to claims to recheck. Java was not patched and no
next-stage features were added.

## Revisions and method

Clean codex/legacy-stomp-delivery; base 8c235e27a0a9fb0adf00857173ee330084d26738;
initial head 51b01a4c7b72e8250241f2a2680cd948ca1b60bb. Source commits:
bf0bcd2820a46b6467d6ae45df913b14b0e9d62e,
fbff928b07fb7af2c1147f6ce5a933f6cb945f18,
51b01a4c7b72e8250241f2a2680cd948ca1b60bb.
Final production 6b602030542759242a5f1f4835d058c6378bde0d; subsequent documentation/
trailing-blank cleanup did not alter executable code/assertions.

Separate review passes examined codec, writer/admission and Python harness.
Initial findings: reports/review-initial-findings.md. Frozen original stomp.rs was
run with minimal byte counterexamples; adapter red test reports/review-subscribe-before.log
exited 101 before fix. Core/proof/reference matched base. Toolchain Rust 1.100.0,
Verus 0.2026.11.29.f823b28, aarch64-apple-darwin; Java source 2f027d88b2a6b4f77d2b100840072df17343d3d8
and v3.5.1 JAR SHA-256 9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5
are independent, not reproducible-build evidence.

## Findings/fixes at original head

| Location/class | Trigger | Fix/check |
| --- | --- | --- |
| P2 stomp.rs:318,392; websocket.rs:356 |Internal literal CR incorrectly forbidden in 1.0/1.1 and subscription IDs|Version-aware raw-CR checks including initial CONNECT/STOMP; literal fixtures and two network regressions|
| P2 stomp.rs:252–253,353–354; websocket.rs:258 |SUBSCRIBE 1.0 body rejected although it must be ignored|Keep bytes in decoder, ignore only in 1.0; codec/adapter/network fixture length 3 with x-NUL-y; newer-version denial retained|
| P2 stomp.rs:177–183 |Initial STOMP 9.9 failed before negotiation, omitting supported versions from ERROR|Pass unsupported offer to adapter; both command variants tested|
| P2 client.py:80–97,135–136 |Independent driver accepted/generated backslash-r for 1.1|Versioned escapes, old raw-CR support, three independent harness cases|
| Quality auth.rs:713–715 |SocketOpen cloned username/password hash solely to obtain account ID|Shared current_account preserves validity/HTTP-touch checks, returns copied ID; auth 13/13, delivery 22/22|
| Test gap delivery.rs |Already-admitted-frame claim lacked real SplitSink check|Controlled real SplitSink passes admitted slot after sender revoke, drops next queued frame, then delivers barrier; no new production safety defect claimed|
| Documentation |Stale 1.2-only client text, omitted owner-progress condition, formatting|Updated scope/admission/sweep/result links|

Sources: [1.0 SUBSCRIBE/grammar](https://stomp.github.io/stomp-specification-1.0.html#SUBSCRIBE),
[1.1 encoding](https://stomp.github.io/stomp-specification-1.1.html#Value_Encoding),
[negotiation](https://stomp.github.io/stomp-specification-1.2.html#Protocol_Negotiation).

## Checked boundaries

Pinned codec probe reproduced 34 cases/64split assertions, fmt and Clippy. Candidate
loss of boundaries/headers/lengths/CONNECT escaping/CRLF justifies a custom bounded
scanner; lack of negotiation alone is not a codec defect. Third broker candidate
was not executed. Own codec 13 tests=10 scenarios+3 properties×256, with independent
literal fixtures, incremental limits, binary bodies, partitions and malformed/truncated input.

Identity remains HTTP principal; owner rechecks before upgrade/CONNECT. Client flags
cannot choose ownership; destinations are authorized before routing. Lease/queue/reap
cover canceled open replies, shutdown rejects new registrations and socket traffic
does not renew HTTP TTL. Core methods/selector remain authoritative. Reused subscription
IDs get fresh installation IDs; immutable Bytes prevents mutable payload lookup reuse.

Writer ready/flush run outside gate; revision/deadline/start_send are synchronous
inside it. Revocation prevents new admission through either old endpoint but not
physical transmission of another live recipient's admitted SplitSink slot. Permits
cover in-flight flush across connection/account/process, close uses priority watch,
enqueue does not await network and reconnect cannot reset retained account budgets.
Controlled backpressure preserves fast-peer operation. No unresolved confirmed
isolation/revoke/budget defect remained in reviewed paths.

## Final executed checks

All successful runs exited 0; Java regressions deliberately exited 1 separately.

| Check | Result | Local report |
| --- | --- | --- |
| Cargo check/build/fmt/Clippy |Clean, no warning suppression|reports/review-final/cargo-*.log|
| Cargo tests |86 passed:20 core, 13auth, 9 Router, 22 delivery, 13 codec, 4 envelope, 5 WS|reports/review-final/cargo-test.log|
| Rust legacy/http/regressions |58/51/6 passed|reports/rust-legacy-5rv9pjru/rust.xml; rust-http-zm9niglr/rust.xml; rust-regressions-kkw6dtza/rust.xml|
| Java legacy/http/all |58/51/176 passed (58+51+11+56)|reports/java-z455d3iq/java.xml; java-wz55qh3e/java.xml; java-ymq1l8wf/java.xml|
| Harness/lifecycle/SHA3 |56/6/3 passed|reports/review-java-harness-final.log; review-java-http-lifecycle.log; review-final/login-asset.log|
| Verus |66 verified, 0 errors|reports/review-final/verus.log|
| Selector/state mutations |2/2 and 5/5|reports/verus-mutations-jt1jqrjz/summary.json; state-mutations-xyz2hi34/summary.json|
| Probe run/fmt/Clippy |34 cases+64splits, exit 0|reports/review-codec-probe*.log|

Diff-check passed. Original baseline 80 tests does not replace final 86. Successful
JUnit has no failures/errors/skips; explicit deselection is not a skip. Extended
assertions were preserved. Legacy readiness uses probes/witness; 0.5s negative windows
remain finite. Processes stopped cleanly, Rust 0/JVM 143/no forced kill, temporary
credentials/DB removed and ports confirmed closed. LibreSSL warning was unsuppressed;
these were loopback tests. No mandatory check/blocker remained.

Evidence: reports/review-final/checks.json, reports/review-java-summary.json,
reports/review-final/evidence.json. All Rust network/lifecycle runs used binary SHA-256
`00a1d4c269099de886e0f2e1c5c82d181acdd3e3ec308177bd0670d443b4a96e`, lockfile
`7ece66b595f34d6bd7d2061bb751f515e05e800fd8f8729ea28dd63649589eb5`.
Dirty flags were documentation/blank-line edits; production matched the stated commit.

## Java deviations and limits

Java regressions:6 failures, 0 errors/skips in reports/java-zoeic6jv/java.xml.
Three negotiation cases (missing-version fallback and unsupported CONNECT/STOMP)
received no answer within 5s. Three old-version cases (literal CR 1.0/1.1, SUBSCRIBE 1.0
body) received Java ERROR. Direct recv_data probes independent of shared codec:
reports/review-java-raw-probe.py and review-java-raw.json. Correct assertions remain
without xfail/skip/language branches; bounded silence does not prove eternal silence.

Only the described legacy broker subset was covered. CRLF old-version extension
makes trailing-CR values ambiguous and encoder rejects them. Absolute 10s writer
timeout differs from Java progress timeout. Origin*=default, append-only history,
non-RSS queue budgets and owner-progress-dependent expiry are explicit limitations.
Verus excludes async/libraries. Extended P2S, P2P, durable sessions, full API/signup,
production/load/TLS/stock-GUI claims were outside this review.

## Commits and local integration

Fixes:948c852fcb70d5a641b9716234bc7ec07c086326 (SplitSink),
642df046192d4103f0164e704b2a73116b52f893 (client escapes),
45e034851453d854cb696e70152b159588a0c8b4 (framing/negotiation),
6b602030542759242a5f1f4835d058c6378bde0d (credential clones), then report/docs.
Main advanced locally from 8c235e27a0a9fb0adf00857173ee330084d26738 by ff-only merge.
Post-merge HEAD/ancestry/clean-tree/reference audit is reports/review-final/merge.json.
No push/publication, branch deletion, reset/force or history rewrite was part of it.
