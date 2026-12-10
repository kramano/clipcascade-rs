# Documentation current-state audit

Audit date: **2026-12-09** (America/Argentina/Buenos_Aires). Implementation baseline:
**`c125bd07c6eea9f64066316ed0cc29680ff4a2ef`**. This docs-only audit used an isolated
checkout of that commit. Later HTTP lockout and P2P adapter work is excluded;
neither is an implemented network feature in this snapshot. No implementation,
tests, workflow, Java reference, pins or recorded evidence were changed.

## Material corrections

| Previous claim or ambiguity | Replacement | Checked source |
| --- | --- | --- |
| The gap inventory still listed account rename/status/logout as missing | Stage 1's mutation slice is complete; read/metadata APIs and UI remain separate gaps | [Router](../server/src/http.rs), [auth owner](../server/src/auth.rs), [account controls](account-session-controls.md) |
| Memory-only sessions; SQL store still a candidate | Memory default, opt-in SQLite records and versioned grants implemented with restart/crash tests | [Config](../server/src/config.rs), [stores](../server/src/sessions.rs), [grants](../server/src/auth_sessions.rs), [durable report](durable-sessions.md) |
| “Today” all runners force memory/P2S | Only the two original P2S runners do; session and Java P2P runners configure distinct profiles | [P2S selection](../tools/runner_support.py), [session runner](../tools/run_sessions.py), [P2P runner](../tools/run_reference_p2p.py), [CLI table](testing-strategy.md#runners-and-profiles) |
| P2P shown as entirely absent or as work to begin from scratch | Core and Java wire contract complete; Rust signaling route/mode, timer/writer/auth integration and real-client transfer still absent | [P2P core](../server/src/p2p.rs), [wire contract](p2p-wire-contract.md), router/config |
| Login policy and P2P proof targets described only as candidates | Synchronous library targets already exist; HTTP lockout and network P2P are not proved or implemented | [Library exports](../server/src/lib.rs), [lockout core](lockout-core.md), [proof scope](verification.md) |
| HTTP route list omitted implemented logout/name/status/discovery/WebSocket routes | Full explicit router inventory; distinguish admin mutation `400 Forbidden` from admin logout `403 Forbidden` | [HTTP table](http-auth.md#routes-and-observable-responses), router handlers |
| Secure-cookie wording could suggest enabling HTTPS | Secure is a cookie flag; binary serves plain HTTP/WebSocket and needs separate TLS termination | [Startup](../server/src/main.rs), config/router |
| Encryption/authentication layers not explained centrally | Client PBKDF2/AES-GCM, SHA3-512 wire credential, salted Argon2id server storage; opaque relay is not crypto verification | [Architecture](architecture.md#cryptography-and-transport), pinned desktop cipher manager, auth owner |
| Durable, P2P and generated-test reports still instructed readers to integrate completed branches | Describe integrated state and retain original branch results separately | [Completed-task review](completed-tasks-review.md), [earlier integration review](parallel-integration-review.md) |
| Release guidance omitted new CI jobs/gates | Document Rust durable sessions, lockout mutations, included-module formatting and separate Java session/P2P matrix | [Workflow](../.github/workflows/check.yml), [release guidance](releasing.md) |
| Hypothesis/replay still called planned in verification guidance | Bounded generated tests and replay implemented; general state machine and fuzzing remain future work | [Protocol properties](protocol-properties.md), test/support and runner selections |
| P2P example required a developer-specific absolute JAR path | Use repository-relative manifest artifact path and the documented Python environment | P2P runner `--help`, [manifest](../reference/java/manifest.json) |
| Issue report used present-tense open counts/main identity | Explicit retrieval-date snapshot; no fresh GitHub inventory or newly claimed client fixes | [Dated issue report](upstream-issues-review.md), [saved inventory](evidence/upstream-issues-2026-12-09.json) |

The current [backlog](remaining-java-port.md) replaces the contradictory baseline/
progress inventories with one table and remaining acceptance criteria. Original
stage numbers are retained. Completed stages 1–2 are summarized with links to
their evidence, rather than left as future implementation instructions.

## Updated documents

- Entry points and operator behavior: [repository README](../README.md),
  [crate README](../server/README.md), [HTTP/auth](http-auth.md).
- Current state and scope: [remaining port](remaining-java-port.md),
  [architecture](architecture.md), [structure](structure.md),
  [compatibility](compatibility.md), [verification](verification.md).
- Commands and integration status: [testing strategy](testing-strategy.md),
  [release guidance](releasing.md), [durable sessions](durable-sessions.md),
  [P2P wire contract](p2p-wire-contract.md), [protocol properties](protocol-properties.md).
- Snapshot wording: [upstream issue review](upstream-issues-review.md).
  This audit is the only new document (15 changed documents total).

## Source and evidence boundary

Checked the router, config/startup, auth/session owner, library exports, Cargo
manifest/lockfile and features, runner selections, pytest discovery and the
committed workflow. The package is `clipcascade-rs` 0.1.0, binary `clipcascade-rs`,
library `clipcascade_rs`; it has no package feature switches for P2P, PostgreSQL
or brokers. Runtime persistence is a boolean environment setting. Rust has no
multi-node coordination. Java's broker option alone establishes no cluster claim.

The Java source is pinned to `2f027d88b2a6b4f77d2b100840072df17343d3d8`;
v3.5.1 JAR SHA-256 is
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
These pins are independent; source-to-JAR reproducibility is not established.
Pinned source is used as behavioral evidence, with explicit defect regressions
and intentional Rust deviations, not as an unconditional correctness oracle.

All **23 source hashes** in the
[committed completed-task summary](evidence/completed-tasks-review-2026-12-09.json)
match the audited implementation. This confirms source identity, not execution
of its tests by this audit. Review counts and raw local `reports/` pointers remain
attached to their original runs. Ignored report paths are historical provenance,
not promised files in a clean clone; committed summaries are distinguished from
raw logs that require the original run directory or a new reproduction.

The [desktop report](desktop-e2e.md), [Java/Rust benchmark](performance.md),
[routing A/B](routing-performance.md) and older review/proof reports retain their
original dates, commits, numbers, hashes and limitations. Their committed evidence
links were checked for existence. No benchmark, GUI experiment, proof or server
suite was rerun, and no hosted CI or registry status was freshly queried.

## Documentation checks actually run

- Relative inline/reference Markdown links, local target paths and heading anchors
  across `README.md`, `server/README.md` and all `docs/**/*.md`. Java submodule
  targets were resolved read-only through Git at the exact source pin; the isolated
  checkout did not need to populate or modify the reference. External URLs were
  not network-validated.
- Compared both operator config tables with all **9** variables in `config.rs`,
  including defaults/ranges, and the HTTP table with all **25** explicit router
  paths and their methods. Read the authorization/CSRF handlers for response scope.
- `cargo metadata --offline --locked --no-deps --format-version=1`: succeeded;
  confirmed package, library/binary names and empty package-feature map.
- Ran `--help` successfully for `run_rust.py`, `run_reference.py`, `run_sessions.py`,
  `run_reference_p2p.py`, `verify_verus.py`, `benchmark.py`, `routing_scaling.py`,
  `summarize_benchmark.py` and `summarize_routing_scaling.py`. Used an existing
  Python environment read-only with bytecode writes disabled; no dependencies were
  installed. Its existing urllib3/LibreSSL warning appeared on network-client
  imports; these help calls made no server/network requests.
- `git diff --check` and a docs-only changed-path check. Source/evidence hashes and
  reference/pin files were preserved. The binary itself has no CLI parser, so
  `clipcascade-rs --help` was deliberately not executed as a help-only command.

## Refresh only after later integration

After **HTTP lockout integration** is merged and reviewed, update the README,
HTTP route/config/response tables, architecture/structure, compatibility, testing
strategy and backlog stage 3 from its actual defaults, trusted-IP rules, unlock
route and measured integration evidence. Keep core proofs distinct from adapter
checks; do not mark account metadata/cap/purge complete unless separately delivered.

After the **P2P network adapter** is merged and reviewed, update those same indexes
and backlog stage 5 from actual mode/STUN options, route, quotas/rate/liveness,
writer/revocation behavior, runner selections and test results. Add the new adapter
report to the documentation index then. Java signaling results must remain separate
from Rust results, and real WebRTC transfer requires its own E2E evidence. Durable
HTTP recovery alone does not establish P2P reconnect or established-channel recovery.

The adjacent implementation tasks own `docs/http-lockout-integration.md` and
`docs/p2p-network-adapter.md`; this audit neither creates nor edits them. Refresh
at the final integration commit, including conflict resolution and combined checks,
rather than following unfinished files from another checkout.

## Unresolved evidence and product questions

No unresolved documentation blocker was found for this baseline. Physical
power-loss/storage behavior, a tested TLS/proxy deployment, mobile/P2P client E2E,
long-running production load and multi-node coordination remain outside the
established evidence. Optional PostgreSQL/broker and later UI/policy work need
separate scope decisions; the backlog does not imply they are v1 prerequisites.
Hosted checks for a future integration/release and current upstream issue state
must be queried separately if those claims are needed. A newer commit requires
its own documentation refresh; this snapshot deliberately does not anticipate it.

## Later integration refresh

The [HTTP/P2P review](http-p2p-docs-review.md) performs the follow-up refresh of
the current indexes after importing the two feature commits. This audit remains
a report of `c125bd0`; its original source hashes, counts and limitations are not
new validation of that integration.
