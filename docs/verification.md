# Verification of the synchronous core

The original legacy selector/Core were checked on 2026-12-04. The December 5
[targeted JSON/CCB1/discovery extension](p2s-verification.md) added real bodies and
properties without extending proof claims to HTTP/async/codecs. Cargo and Verus
use the same `recipients.rs`, `routing.rs` and `state.rs` in `clipcascade-rs`.
HTTP/auth and network modules call that library but are tested separately.
Kani, TLA+/TLC and Loom have not been run. The later
[account lifecycle policy](account-lifecycle-policy.md) adds executable quota and
cutoff proofs with independent property tests and three negative mutations;
its SQL transactions and startup/session effects remain outside Verus.

The independent [P2P core](p2p-core.md) is now included by the same library target;
its [proof/mutation report](p2p-core-mutations.md) distinguishes verified bodies
from separately tested adapter obligations. The [lockout core](lockout-core.md) and its
[mutation report](lockout-core-mutations.md) similarly cover synchronous policy,
not HTTP login enforcement. Both adapters are now implemented;
[their integration review](http-p2p-docs-review.md) separates runtime checks from
the unchanged synchronous production proof bodies. The [completed-task review](completed-tasks-review.md) records the later
196/0 whole-library result with source hashes; it is not a new run by this
documentation audit. Counts below describe the historical P2S work.

## Selector contract

The [legacy snapshot contract](legacy-recipient-selection.md) excludes targeted
headers. Independent `eligible` specifies user ownership, both valid logins,
subscription, echo/opt-out and receive limit. With no `requires`,
select_legacy_recipients proves soundness, completeness, result length<=input and
no duplicates conditional on unique input IDs. Duplicate-input soundness is
existential. Empty/revoked cases and full u64 domain are accepted; wire safe-integer
normalization belongs to the adapter. Prefix-loop invariants impose no artificial
connection-count bound. Snapshot order is runtime-tested, not a separate proved postcondition.

## State contracts

See [commands/trust boundary](legacy-state-core.md). Core fields are private;
new/default establish well_formed, and all covered mutating methods preserve it.
Safe external Rust cannot fabricate tables around these methods. The invariant
connects unique auth events, nonreused table indices, matching connection/login
ownership, open=>valid login, subscriptions to existing/nonfuture generations and
unique (ConnectionKey, SubscriptionId). Historical active alone never implies readiness.

| Executable function | Proved behavior beyond invariant preservation |
| --- | --- |
| new/default | Empty well-formed state; Default calls verified new |
| register_login | Exact fresh valid entry on Applied; old entries unchanged; returned user/event match; replay cannot undo revoke |
| connect | Applied gives requested live login/key; immutable ownership, nondecreasing generation; stale/equal/failure leaves state unchanged |
| subscribe | Applied establishes readiness; nonlive/failure does not mutate |
| unsubscribe | Matching live key/ID becomes inactive; unrelated subscriptions preserved; nonlive no-op |
| disconnect | Exact key becomes nonlive; other slots preserved; stale no-op |
| revoke_login | Login invalid; foreign logins/connections, identities/generations preserved |
| revoke_user | All target-user logins invalid; foreign state/identities/generations preserved |
| snapshot | Authoritative entries, complete original registry and unique IDs; current indexing is described in user-routing.md |
| publish | Calls verified selector; sound/complete unique recipients; message/size/sender preserved; nonlive sender yields no effects |
| delivery_is_current | Exactly equivalent to deliverable for both keys/logins, ownership, readiness and policy |
| ConnectionKey::successor | Generation increases by exactly 1; None at u64::MAX |

Revocation composes with open=>valid, preserved login records and publish/currentness
requiring live endpoints. Replayed auth cannot revive an old login; fresh events
rely on trusted fresh authentication. Induction covers arbitrary finite command
sequences, not bounded model checking. Index exhaustion at usize::MAX refuses
insertion; the arithmetic is proved without allocating impossible tables. Maximal
generation is runtime-tested.

Exact Close sets/uniqueness and Status results also have an independent runtime
model. Formal postconditions do not claim Close completeness/execution, eventual
close or exactly-once. Identity-history compaction is future work.

## Shared bodies, pins and trusted base

`verus!` erases spec/proof/ghost for Cargo, without alternative cfg-selected bodies.
Target functions have no external_body, axioms or assume; the runner uses
`--no-cheating`. Structural relates enum/newtype comparisons to logical equality;
private spec views preserve field privacy. Mutable postconditions use final(self).

| Component | Recorded version |
| --- | --- |
| Verus |0.2026.11.29.f823b28|
| Commit |f823b28ad5034dfc7cd88674241558cf543682e0|
| Rust/Cargo |1.100.0|
| Cargo vstd |=0.0.0-2026-11-29-0413|
| Bundled Z3 |4.16.0|
| proptest |=1.12.0|
| Historically executed target |aarch64-apple-darwin|

Pins/checksums are in tools/verus-toolchain.json, rust-toolchain.toml and Cargo.lock.
Listed additional targets are not automatically tested. Cargo vstd and bundled
verifier vstd correspond to the same release.

Trusted base: Verus frontend/erasure, SMT, vstd specifications for collections/indexing/
arithmetic, Rust compiler/stdlib and hardware execution. OOM/allocator abort is not
excluded. External assumptions: authenticated identity, stable auth events, auth/revoke
serialization, correct socket/subscription-ID binding, immutable MessageId body and
separate namespaces on Core replacement. The adapter must coordinate currentness
with admission atomically. Clock/expiry, codecs, queues/writers, HTTP and the entire
wire contract are not proved. Extended routing has its own explicit proofs.

## Commands

```sh
# Explicit installation requires network; normal verification is offline.
python3 tools/verify_verus.py --install
cargo fetch --locked
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
python3 tools/check_extended_mutations.py
python3 tools/check_p2p_mutations.py
python3 tools/check_lockout_mutations.py
```

The runner checks installed version/commit and Rust/vstd pins, then invokes
`verus server/src/lib.rs --crate-type=lib --edition=2024 --target=<pinned-host>
--no-cheating --time`. `--source /absolute/path/lib.rs` selects an isolated mutation
copy. Installation follows pinned official [INSTALL](https://github.com/verus-lang/verus/blob/release/0.2026.11.29.f823b28/INSTALL.md)
and [toolchain](https://github.com/verus-lang/verus/blob/release/0.2026.11.29.f823b28/rust-toolchain.toml).

## Historical results: December 4

Selector slice-API preparation 424d44b atop d1bf130 passed 13 tests, Verus 6/0 and 2/2
mutations. The new state implementation in codex/legacy-state-verus passed
check/build/fmt/diff-check, 20 tests (13 selector+7 state), Verus 65/0, five state and
two selector mutations. Verus counts include generated functions, not independent
protocol requirements. State used 256 sequences of 1–159 commands; four selector
properties used 512 cases each. Test times 5.27s/14.48s during parallel mutation
builds are not benchmarks; peak memory was not measured.

`reports/state-mutations-ubgypdlg/summary.json` records commands/hashes/versions/times.
Baseline 65/0 took 4.080s. Each runtime witness exited 0, then Verus rejected the
intended property with 64 verified/1 error and exit 1:

| Mutation | Obligation |
| --- | --- |
| Allow revoked connect |CONNECT_LIVE|
| Ignore generation |Key-status/live equivalence; stale disconnect closes replacement|
| Keep login valid on revoke |REVOKE_LOGIN|
| Forge snapshot user |SNAPSHOT_AUTHORITATIVE|
| Ignore revoked sender in currentness |delivery_is_current/deliverable equivalence|

Selector report: `reports/verus-mutations-agglpmdb/summary.json`, same baseline,
two runtime witnesses and expected proof failures. Compilation errors, timeouts,
unsupported code and failing baselines do not count; sources are hash-checked after
isolated mutation. Java/reference/shared tests were unchanged; no Rust network server
existed at that stage, so core tests were not presented as a network pass.

After merged 724804, four Clippy warnings were fixed: verified Default calls new,
and three unnecessary Delivery clones became copies. State tests use default.
Retest:20 Rust tests, clean check/build/fmt/Clippy, Verus 66/0 (new Default body),
7/7 mutations. Reports: `reports/state-mutations-_13qs2ls/summary.json` and
`reports/verus-mutations-y5s6qnd8/summary.json`. Earlier 65/0 remains historical.

## Historical HTTP integration: December 5 before review

Binary auth used the unchanged Core. Runtime tests implemented/check trusted
identity and auth/register/revoke ordering without adding HTTP/SQL/Tokio to Verus.

| Check | Result |
| --- | --- |
| Cargo check/build/fmt/Clippy |exit 0, no warnings|
| Cargo test |35:13 selector, 7 state, 10auth, 5 Router|
| Verus |66 verified, 0 errors|
| Selector/state mutations |2/2 and 5/5; baseline 66/0, mutants 65/1|
| Java/Rust HTTP |40 each, 11 explicitly deselected; clean shutdown|
| Lifecycle/harness/SHA3 |5/4/3|

Reports: `reports/verus-mutations-4a4dftiz/summary.json`,
`reports/state-mutations-d5yxr34m/summary.json`, `reports/java-80zudbfu/java.xml`,
`reports/rust-http-7qalfe4j/rust.xml`. Real package copies include migrations/assets;
all runtime witnesses exited 0 and production-source hashes remained unchanged.
HTTP coverage included forms/header-CSRF, cookie rotation/lifetime/replay, roles,
metadata units, logout and self/admin-password/delete revocation with no denied effects.
Eleven WS cases were excluded; SHA3 checks were independent but not full GUI E2E.

Auth properties used 128 sequences of 1–99 actions. Oneshot barriers controlled old
credential results after password change and bodies arriving after logout/revoke
following middleware principal load, including late session saves. No random sleeps
were used as race evidence. [Independent HTTP review](http-auth-review.md) expanded
to 39 runtime tests and 51 HTTP cases/server without changing proof targets.

## Optional lifecycle modeling

TLA+/TLC may help investigate coordination outside the synchronous proof. A future
finite model could include two users, bounded logins/connections/queues/generations,
owner, pending effects, writer and explicit revoke acknowledgment. Check isolation,
stale-generation safety, no new post-revoke admission and ability to close despite
full data queues. Eventual close additionally requires scheduling/transport-progress
assumptions. Never promise no later received bytes after logout.

TLC checks the chosen finite model, not its correspondence to Rust or arbitrary
client counts. Map model actions to commands/effects and turn counterexamples into
executable regressions. A model would live in verification/tla/ when implemented;
none exists. The actual revision gate has controlled interleaving tests, not a
formal async proof. [TLA+/TLC reference](https://lamport.azurewebsites.net/pubs/spec-and-verifying.pdf).

Kani is optional for local arithmetic/length budgets or bounded real-code harnesses,
not a prerequisite. Keep unwinding checks enabled and disclose bounds;
[unwinding limits](https://model-checking.github.io/kani/tutorial-loop-unwinding.html).
Loom is relevant only for actual custom atomics/locks; it requires instrumented
primitives and cannot see arbitrary library operations. Do not build concurrency
infrastructure just to use it; [limitations](https://docs.rs/loom/latest/loom/#limitations-and-caveats).

## Evidence requirements

Record property, real function/model, assumptions/bounds, versions/target, command,
resources/time and full result. A deliberate violation must be detected and valid
paths must remain reachable; contradictory assumptions can make proofs vacuous.
Save counterexamples as regressions rather than narrowing inputs to get green checks.
Timeout/unknown/skips are not success. Expensive tools get explicit budgets rather
than all being enabled by default. Network/property tests complement proofs;
bounded Hypothesis wire/lifecycle scenarios and portable replay are implemented;
a general external state machine and malformed-wire/cargo-fuzz work remain planned.
Publication CI configuration is separate
from proof results actually observed on a hosted runner.
