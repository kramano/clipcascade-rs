# Parallel workstream integration review

Review date: 2026-12-09. Base: `e539ee1`. Reviewed heads:

| Workstream | Branch | Head |
| --- | --- | --- |
| Account/session controls | `codex/account-session-controls` | `653bf15` |
| Independent P2P core | `codex/p2p-core` | `e624c38` |
| Generated P2S contract and replay | `codex/protocol-properties` | `b24b40a` |

All three were merged without conflicts in an isolated review worktree before
combined validation. This report does not claim a public release or live P2P
server support. The Java source/submodule, release artifact and pins are unchanged.
Disposition: review fixes are complete and the combined tree passes the Rust
integration gates below; approved for local merge to `main`.

## Findings and resolutions

1. **Pre-CONNECT assertion confused TCP reset with an open revoked socket.**
   The first combined Rust run had 429 passes and one failure: the rename case
   received `ConnectionResetError` after its late CONNECT. The invariant requires
   denial of the revoked transport; TCP reset is a valid observation of closure.
   A shared helper now accepts WebSocket Close, closed-connection, reset and broken
   pipe outcomes. It still fails on CONNECTED/data, timeout and unrelated I/O
   errors. Thirteen harness cases exercise these positive and negative controls.
   Both logout and account-change pre-CONNECT tests use it. No server code changed.
2. **The new P2P mutation checks were absent from CI.** Added
   `tools/check_p2p_mutations.py` to the existing proof job. Explicit rustfmt checks
   cover the two new test files included through `include!`, which ordinary Cargo
   formatting does not traverse.
3. **Top-level documentation still described implemented tests as future work.**
   Updated coverage, architecture, structure, remaining work and release gates,
   including the packaged README. P2P is explicitly a pure core with adapter
   obligations, and bounded Hypothesis scenarios are not described as a general
   protocol state machine.
4. **Java can admit a late CONNECT after logout on a cold server.** A focused
   post-fix Java run failed one of five pre-CONNECT cases. A fresh diagnostic run
   repeated `/logout-session` 30 times: the first returned a text `CONNECTED`
   after HTTP logout had completed; the other 29 closed. This is different from
   the Rust TCP-reset test issue, and the unchanged assertion rejects it.
   The pinned source registers transports in
   `LiveWebSocketService.afterConnectionEstablished`; its post-registration
   session recheck applies only to persistent sessions. In memory mode,
   `SessionService.logoutAllSessions` expires HTTP sessions and closes the current
   transport map, without a corresponding late-upgrade admission check. This
   supports an upgrade-registration race; the network experiment does not control
   that exact scheduling interleaving. Rust registers/rechecks admission through
   its serialized owner and has controlled tests for that boundary. The identical
   30-case cold-start diagnostic passed on Rust; this repetition is supporting
   evidence, not an exhaustive concurrency proof. No Java fix,
   added delay, skip or language-specific expectation was introduced.

The review also traced durable mutation/version/revocation ordering, cancellation
and rollback, actor reauthorization, queued writer admission, P2P generation and
UUID reuse, user isolation, quotas/token arithmetic, and generated-test cleanup,
oracle independence and replay sanitization. No additional production blocker was
found in those paths.

## Fresh validation on the combined tree

Reports below are local ignored artifacts under `reports/` in the review worktree,
not committed test fixtures. Python: 3.9.6, Hypothesis: 6.141.1, Rust: 1.100.0.
Network profile: `p2s-memory-sessions`; tests use disposable loopback servers.

| Check | Result / evidence |
| --- | --- |
| `cargo test --workspace --locked` | 142 passed; `parallel-review/cargo-test.log` |
| Cargo fmt, explicit included-file rustfmt, strict Clippy | Passed; `parallel-review/clippy.log` |
| `tools/verify_verus.py` | 151 verified, zero errors; `parallel-review/verus.log` |
| Legacy/state/extended/P2P mutation runners | 2 + 8 + 13 + 14 = 37 detected, each with runtime witness and intended proof rejection; `parallel-review/*mutations.log` |
| First Rust `--suite all` | 429 passed, one test-only reset failure; `rust-all-oepfcyom/rust.xml` |
| Final Rust `--suite all`, local property budget | 443 passed, zero skips/errors/failures, 48 generated scenarios completed in 544.34 seconds; `rust-all-a19o3ke1/rust.xml` and `protocol-failures/completed.jsonl` |
| Rust `--suite regressions` | 18 passed; `rust-regressions-01fhi4g4/rust.xml` |
| HTTP/WebSocket lifecycle tool | Six passed; `parallel-review/lifecycle.log` |
| New revoked-CONNECT harness controls | 13 passed; included again in the final full run |
| Rust cold-start logout/pre-CONNECT repetition | 30 passed; `rust-all-g5p3ud26/rust.xml` |
| Java `--suite baseline`, before helper fix | 417 passed, 13 deselected; `java-8o_e7gqf/java.xml` |
| Java focused pre-CONNECT, after helper fix | Four passed, one failed; `java-5o6qgmzp/java.xml` |
| Java cold-start diagnostic repetition | 29 passed, first case failed with CONNECTED; `java-vjx04vz7/java.xml`, `parallel-review/java-preconnect-diagnostic.log` |
| Java portable corpus replay | Failed with Spring `StompConversionException` at split CRLF, as recorded by the property workstream; `java-nzu1ek7u/java.xml` and server log |
| Source crate packaging/build verification | `cargo package -p clipcascade-rs --locked --offline` passed from clean commit `65f645c`; 35 files, archive rebuilt, VCS metadata clean and new modules/test includes present; `parallel-review/package.log` |
| Browser login digest asset | Three independent SHA3 vectors passed |

The focused wrappers replace pytest selection only. Their launch metadata
says `all`, but their JUnit counts are focused results, not full-suite passes.
The successful Java baseline run does not exclude the subsequently observed
cold-start race. Java's generated suite also retains its separate documented
CRLF defect; a green full Java run is not claimed.
All completed server runs in this table shut down cleanly without a forced kill.
The final full run started on `3328ced` with the test/helper changes later committed
as `65f645c`; its metadata correctly records a dirty tree. No server executable
source changed during review. Packaging used clean `65f645c`; subsequent changes
only finish this review report and do not change the crate or test inputs.

## Limits and merge boundary

The local property budget is four examples for each of 12 tests (48 generated
scenarios); the larger 144-scenario CI budget has not been run in this review.
Negative network observations remain bounded to 0.5 seconds. Proofs establish
the synchronous core contracts, not asynchronous transport, SQLite or WebRTC.
P2P history retention and allocation costs remain documented limitations of the
first core slice. No new desktop/mobile, persistent-session, P2P network or
multi-node validation is claimed. Hosted Actions have not run on these local
integration commits. Merge is local; no push or publication is part of this review.
