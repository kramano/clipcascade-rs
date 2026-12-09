# P2P negative controls and validation

The [core contract](p2p-core.md) defines semantics and the future adapter boundary.
The negative controls exercise the actual `server/src/p2p.rs` executable bodies.

```sh
python3 tools/check_p2p_mutations.py
```

Each run first verifies the unmodified complete library. Every mutation is made
in a disposable full-package copy, compiled with the pinned offline dependencies,
and exercised by a library-test witness that asserts the *incorrect* behavior.
Only then must Verus reject the named contract/invariant. An unsupported feature,
parse/compile error, timeout, passing proof or unrelated diagnostic is a failure
of the control, not successful bug detection. `--only NAME` may select controls;
a selected subset is explicitly reported as a subset.

| Control | Runtime witness | Required proof rejection |
| --- | --- | --- |
| snapshot-foreign | Foreign user's peer appears in a room | Snapshot membership invariant |
| snapshot-incomplete | Existing same-user peer is absent | Snapshot membership invariant |
| duplicate-uuid | Two connections get the same UUID | Registration uniqueness invariant |
| stale-disconnect | Old generation closes its replacement | Exact-key changed/live postcondition |
| revoked-auth-replay | Revoked event is returned as a valid registration | Registration result contract |
| revocation-keeps-peer | Revoked login retains a live peer | Revocation loop's exact update invariant |
| revoke-foreign-user | Revoking one user removes a foreign peer | Foreign-login preservation invariant |
| route-foreign | OFFER reaches another account | Routing soundness postcondition |
| route-incomplete | A valid self-targeted OFFER disappears | Routing completeness invariant |
| pending-revoked-sender | Delivery remains current after sender logout | Exact currentness equivalence |
| assignment-order | First join effect is PEER_LIST | ASSIGNED_ID-first postcondition |
| quota-off-by-one | Per-user zero cap admits a peer | Exact cap comparison |
| token-config-substitution | Rate 1 is replaced by rate 2, allowing a message at 500 ms | Constructor retains configured rate |
| token-undercharge | Consuming a token subtracts only 999 millitokens | Exact credit/charge postcondition |

The runner records pins, production-source SHA-256 hashes, commands, exit statuses,
timings and full diagnostics in `reports/p2p-mutations-*`. It verifies that the
production sources remain unchanged. Each invocation has its own build cache
under `target/p2p-mutations/<report-name>`; normal workspace builds use a separate
cache. Within one invocation mutants run sequentially. The witness is attached only to
the copied library under `cfg(test)`; it executes the real core bodies without
linking or starting the unrelated HTTP binary. Verus uses that same copied crate
root with the test-only module disabled.

## Build-cache isolation correction

During development an earlier runner shared the workspace target directory.
An overlapping workspace test process observed the intentionally broken
`delivery_is_current` artifact and failed the pending-delivery regression, despite
unchanged production-source hashes. Cargo's build lock does not cover the whole
later test-execution lifetime. That run is retained under
`reports/p2p-core-validation-shared-target-rejected` and is not acceptance evidence.

The corrected runner allocates a distinct target directory per invocation. The
workspace package artifacts were cleaned, and acceptance requires a fresh complete
mutation run and an unmodified workspace run with isolated caches. This is a test
harness correction; no production contract or assertion was weakened.

## Fresh validation: 2026-12-09

Executed in `/private/tmp/clipcascade-p2p-core`, branch `codex/p2p-core`, based on
`e539ee10ecb5c6b1ad545a780bfebeccdbec21b8`. No Java process, HTTP/WebSocket contract
suite or WebRTC client was run for this pure-core slice. The inspected Java
source checkout matched the pinned commit and had no local changes.

| Command | Fresh result |
| --- | --- |
| `cargo check --workspace --locked --offline` | Exit 0 |
| `cargo fmt --all -- --check` | Exit 0 |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | Exit 0; no warnings |
| `cargo test --workspace --locked --offline` | Exit 0; 133 passed, 0 failed, 0 ignored |
| `python3 tools/verify_verus.py` | Exit 0; 151 verified, 0 errors, including the existing core |
| `python3 tools/check_p2p_mutations.py` | Exit 0; 14/14 runtime witnesses passed and named proof failures detected |
| `git diff --check`, `git diff --cached --check` | Exit 0 |

The eight new P2P tests include three independent proptest checks, each with 256
cases: state sequences of 1–179 operations, full-u64 time sequences of 1–179
operations and fractional/backward-time sequences of 1–239 operations. Fixed
regressions cover assignment ordering, complete self-inclusive lists, stale
reconnect, revoked auth replay/pending delivery, untrusted sender claims, exact
zero/global/per-user quotas, maximal identifiers and token arithmetic boundaries.
The workspace total comprises 2 library, 99 binary, 4 extended routing, 8 P2P,
13 recipient and 7 state tests; there are no doc tests.

Tools: Rust 1.100.0, Verus 0.2026.11.29.f823b28, target aarch64-apple-darwin,
vstd 0.0.0-2026-11-29-0413, proptest 1.12.0. Verification uses `--no-cheating`.
Tool binaries were read from the already installed pinned checkout through a
worktree-local symlink; no dependency versions or shared environments changed.

Full local evidence:

- `reports/p2p-core-final/summary.json` and its command logs.
- `reports/p2p-mutations-jsaw_tvg/summary.json` and all 14 runtime/proof log pairs.
- Final P2P source SHA-256:
  `425d83169ebd6eb9e6860ae319c18eb0354f5abeb96e22995ce2c8067abd5208`.
- Final P2P tests SHA-256:
  `8fc7bbafce133fec9f8c5dcefa50005cbc72aedca90671c2f4164fe780251bbc`.

The final mutation report was additionally checked for the exact executed witness
name in every log, so an empty test selection cannot count as success. All source
hashes still matched after the run. Reports are local ignored artifacts; this
checked-in record provides the concise result and reproducible commands.

Integration overlap is only `server/src/lib.rs` (`pub mod p2p;`). Existing P2S,
auth/HTTP/WebSocket code, dependencies, shared Python contract/support code and the
Java reference are unchanged. The new files can be reviewed/integrated separately;
no merge, push or release publication is part of this work.
