# Independent extended P2S review

2026-12-05, complete diff from main a270a5afb1db95c440bab81888bb1fe1bc26bec6
to codex/p2s-targeted-ccb1 at 57c7d58d312622794454c923faf6935269209733, including
contract, Core/Verus, adapter, tests and runners. Results below were rerun, not
inherited from author reports.

## Findings and fixes

CCB1 rejected unknown root/metadata keys with escaped lone surrogate (`\ud800`/`\udc00`)
when decoding every key as Rust String. The bytes/JSON escapes are valid; stock
mobile BinaryProtocol.encodeFrame can produce them, and mobile/desktop/Java decoders
accept them. This prevented relay of permitted extra metadata.

Fix: read keys as Serde RawValue, interpret recognized names only, leave unknown
keys opaque. Full UTF-8/JSON validation, required fields, escaped aliases, duplicate
last-value semantics and unchanged byte relay remain. Added internal regressions
and four common cases (high/low surrogate at root/metadata); pre-fix Rust reproduction
is in reports/p2s-review-final/ccb1-key-fix/.

Documentation fixes replaced stale HTTP deselection counts (then 51 HTTP/147other of 198),
future-STOMP wording and claims that Hypothesis/fuzzing already existed. Actual
integration and planned tests are distinct. Routing rules/proof obligations, old
assertions/selection and Java reference were unchanged. TTL regression sensitivity
was rechecked; no other confirmed defect remained in reviewed executable/proof paths.

## Reviewed paths

Capabilities use exact first header/default semantics across 1.0/1.1/1.2. Capability,
readiness and login validity remain distinct. User-scoped discovery/opt-in updates,
instance namespace/nonreused counters and full-generation resolution precede Core
policy. Targeted JSON permits legacy targets/conditional echo; binary requires size
and both capabilities with no echo.

CCB1 validates magic, BE length, 65536-byte envelope, one UTF-8 object, required fields
and Jackson isFragmented coercions while preserving opaque payload. Transport,
STOMP, envelope and declared original-size lengths remain distinct. Validation
precedes indexing/allocation; only target-header limit is expanded to 32768 bytes.

All message kinds share bounded reservations through flush, separate revoke signal
and short revision/start_send gate with no network await. Admission rechecks both
endpoints, installation/revision and every listed peer's TTL. Controlled Sink/paused-time
tests cover queued/in-flight/revoke/resubscribe/overflow/cancel/shutdown.

Real routing/state bodies have declarative independent specs and unique Core snapshots;
no new assume/external_body/axiom/cfg copy. Map/set oracle is independent. Mutants
require runtime witnesses and related proof failures. Runners enforce explicit suites,
readiness/JUnit/no hidden skips/cleanup, 600s all timeout and 300s subsets.

## Fresh results

Final executable fix c4831f0; subsequent edits were docs. Full logs/hashes/exit codes
are reports/p2s-review-final/reviewed/. Earlier 265/265 network, 114Rust, 93/0 baseline
remains separately under reports/p2s-review-baseline/ and is not substituted here.

| Check | Result | Report |
| --- | --- | --- |
| Java all |269 passed, 0 skips, 263.81s|reports/java-06qzev7c/java.xml|
| Rust all |269 passed, 0 skips, 254.24s|reports/rust-all-fwdaijrm/rust.xml|
| Rust regressions |10 passed, 7.02s|reports/rust-regressions-jmu2uq2a/rust.xml|
| Java regressions |10substantive failures, 0 errors/skips, 23.85s, exit 1|reports/java-ugan9m7u/java.xml|
| Cargo test |117 passed:93 binary+24 core; none ignored|cargo-test.log|
| Cargo check/build/fmt/Clippy |exit 0, no warnings|cargo-*.log|
| Harness/lifecycle/SHA3 |67/6/3 passed|harness.log, lifecycle.log, sha3.log|
| Verus |93 verified, 0 errors|verus.log|
| Selector mutations |2/2|reports/verus-mutations-besravfx/summary.json|
| State mutations |5/5|reports/state-mutations-ub77rm_v/summary.json|
| Extended mutations |13/13|reports/extended-mutations-3l_41h4c/summary.json|

Short log names are under reviewed/. Shared suite:202 network (51 HTTP, 58 legacy,
11old extended, 82new) plus 67 harness. Both JUnit contain the four surrogate cases.
All four server processes stopped cleanly, no forced kill, Rust 0/JVM 143. Twenty
witnesses each passed; mutants each produced 92 verified/1failing function, exit 1.
proof-audit.json checks logs; source-audit.json checks 63 code/test/tool/config hashes
against c4831f0. audit.py/summary.json validate JUnit, cleanup, hashes/proofs/reference.

Additional jackson-probe evidence:17 coercion cases against pinned release JAR,
8 RawValue probes and stock mobile/desktop surrogate reproduction. TTL mutation
removes only minimum-peer deadline, compiles, then fails with `expired peer snapshot
entered sink`, exit 101; baseline passes. Final workspace reran it on final auth.rs.
Unsuppressed LibreSSL warning concerns loopback HTTP/WS, not TLS. Diff-check passed;
no required check remained blocked.

## Local integration and limits

Behavior fix c4831f0 and separate documentation/review commit were integrated locally
with no-ff after checking clean tree/unchanged main. refs/merge parents/tree equality/
reference audit: reports/p2s-review-final/reviewed/merge.json. No push/publication or
branch deletion was authorized by that integration.

Ten separate regressions retain identical correct expectations: six STOMP issues,
ready-only HTTP discovery and CCB1 trailing JSON/garbage/UTF-16+BOM rejection.
Java HTTP SimpUser sessions differ from update subscribers; readTree over a byte
slice does not enforce full UTF-8 JSON consumption, unlike desktop decoding.
Pinned sources and live JAR failures substantiate deviations, not hidden skips.
Source 2f027d88b2a6b4f77d2b100840072df17343d3d8/JAR SHA-256
9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5 remain independent.

Exact installation/revision/clocks/parsers/async writer remain outside Verus.
Admitted bytes may arrive after revoke; negative windows last 0.5s. Append-only history
and queue-not-RSS budgets remain. P2P, durable sessions, stock-client E2E, production
and benchmarks were not performed in this stage; later reports are separate evidence.
