# Testing strategy

Agreed on 2026-11-25. This is a development strategy, not a claim that every listed
test exists. Current coverage: [compatibility](compatibility.md), [P2S validation](p2s-validation.md)
and [user routing](user-routing.md). Scaling checks span 4–1024 connections;
measured results are in [routing performance](routing-performance.md).

## Tools and boundaries

| Layer | Tool | Status and purpose |
| --- | --- | --- |
| External contract | Python/pytest | Same HTTP/STOMP/P2S expectations for Java and Rust |
| Client/runners | pytest | Independent parsing, selection, report completeness and cleanup checks |
| External generated tests | Hypothesis/pytest | Implemented: bounded wire/lifecycle generators, independent recipient oracle and portable replay; general state machine remains future work |
| Internal generated tests | Rust/proptest | Implemented: recipient, transition, capability/target/snapshot models and arbitrary CCB1 bytes |
| HTTP/auth integration | Rust, SQLite/Core, Tower | Real backend, middleware and controlled verify/admit/revoke ordering |
| Durable sessions | Shared restart runner, SQLite component tests | Clean/SIGKILL recovery, persisted revocation and stale-save/commit schedules; [scope](durable-sessions.md) |
| P2P signaling | Independent Python client and Rust/Java runners | Fixed/generated/replay, real heartbeat, strict regressions and limits; [scope](p2p-wire-contract.md) |
| Rust fuzzing | cargo-fuzz | Selected, not implemented |
| Formal verification | Verus | Actual synchronous core; see proof reports for scope and assumptions |

Historical HTTP-stage counts were 51 shared HTTP cases, 19 harness checks, 20
core tests, 13 auth tests and 9 HTTP/router tests (42 Rust tests after inaccessible-name
regressions). Verus then checked 66 obligations with zero errors; seven mutations
were detected. These are dated stage results, not current counts. Later reports
record extended protocol and routing checks.

Formal verification does not prove middleware, SQLite, Tokio or network delivery.
The actual owner and controlled writer interleavings cover async admission/revocation
separately. Runtime scenarios and independent expectations are documented in
[server/tests/README.md](../server/tests/README.md).

Shared tests receive a URL, credentials and profile. They do not import server
code, inspect its database or branch on implementation language. Process setup
belongs to `tools/`:

```sh
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
.venv/bin/python -m pytest tests/harness
```

Markers are explicit and strict; unimplemented paths or failures are not hidden
by automatic skips. Auth tests control snapshot/verify/admit/commit order directly;
random sleeps are not evidence of a revocation race being handled. The external
oracle must not call the algorithm or parser it is testing. Internal tests may call
real implementation functions while deriving expectations independently.

## Runners and profiles

Updated for [HTTP/P2P integration](http-p2p-docs-review.md). Run from the repository
root with the dependencies in `requirements-test.txt` installed. These are
separate selectors and launchers, not interchangeable `--profile` flags.

| Entry point | Actual configuration / selection |
| --- | --- |
| `tools/run_rust.py` | Builds Rust; disposable `p2s-memory-sessions`; default `--suite http`; `--interactive` retains a server until Enter |
| `tools/run_reference.py` | Starts checksum-verified Java JAR; P2S, memory sessions, internal broker, signup disabled; default `--suite http`; optional `--jar PATH` still checks the pin |
| Both P2S runners | `--suite http/legacy/extended/all/baseline/properties/replay/regressions`; `--replay FILE`; `--property-budget local/ci` (default local). No `--profile` option |
| `tools/run_sessions.py --server rust` or `--server java` | Separate `tests/sessions` restart suite; `p2s-durable-sessions`, with per-case persistence/TTL transitions including memory mode; `-k EXPRESSION` narrows selection |
| Java session options | `--jar PATH`; `--java-write-delay-ms 0` default; `500` explicitly reproduces delayed-flush defaults, including known crash failures |
| `tools/run_reference_p2p.py` | Starts Java `p2p-memory-sessions`; default `--suite fixed`; `--profile` accepts only that P2P profile |
| `tools/run_rust_p2p.py` | Same selections as the Java launcher; starts the real Rust P2P binary |
| `tools/run_account_lifecycle.py --server rust\|java` | Shared cap/purge/login/restart checks; `--suite regressions` asserts atomic quota and safe immediate name reuse |
| `tools/run_lockout.py --server rust\|java` | Shared lockout/restart checks; `--suite regressions` selects strict security/capacity corrections |
| `tools/run_sessions.py --server rust\|java --mode p2p` | P2P memory/durable recovery and revocation |
| P2P selections | `fixed/generated/slow/limits/rate/regressions/spoofing/races/all`; `all` is fixed + generated/replay + slow. `--replay FILE` selects only that fixture; matrix uses `--global-cap`, `--user-cap`, `--rate` |
| P2P external mode | `--base-url URL` checks an already configured disposable endpoint and never starts/stops it; both implementations have standalone launchers |

P2S `all` selects `tests/contract` and `tests/harness`, including generated cases
and corpus replay. `baseline` excludes `properties` and `replay`; `regressions`
selects `tests/regressions`. HTTP-only runs do not execute WebSocket or harness
cases. `all` does not include the separate `tests/sessions` or `tests/p2p` network
suites. Default pytest discovery is also only contract + harness. Java generated
P2S fails the split-CRLF defect; Java P2P zero-cap/race correctness suites remain
explicit failures rather than weakened compatibility claims.

For direct P2S pytest, `--profile p2s-memory-sessions` selects expectations and
requires an externally configured disposable `--base-url` plus private test
credentials. It does not change the external server. The restart suite needs its
runner-provided process fixture; selecting a durable label alone is insufficient.
P2P uses its dedicated plugin; see [commands](p2p-wire-contract.md#commands-and-selection).

```sh
.venv/bin/python tools/run_rust.py --help
.venv/bin/python tools/run_reference.py --help
.venv/bin/python tools/run_sessions.py --help
.venv/bin/python tools/run_reference_p2p.py --help
```

These Python help paths exit before building or starting a server. The Rust
binary itself has no CLI parser; invoking it with `--help` is not a safe help check.

## Generated wire data

Generate Unicode, empty fields, binary NUL bodies, boundary sizes, malformed
lengths, headers and stream partitions. Properties should establish:

- Partitioning a valid STOMP stream across WebSocket messages preserves processing;
  several STOMP frames may share a WebSocket message.
- `content-length` counts bytes, and an embedded binary NUL is not an early terminator.
- Valid JSON/CCB1 preserves contract-defined contents.
- Invalid input causes no panic, cross-user disclosure or unbounded accumulation.
  Resource claims need explicit budgets, metrics and bounded observation time.

Round trips alone are insufficient: encoder and decoder can share a bug. Use
independent vectors and real servers. The client covers 1.0/1.1/1.2; see the
[codec evaluation](stomp-codec-evaluation.md).

## Multi-client model

The current [generated suite](protocol-properties.md) uses bounded composite
strategies and permutations of unsubscribe/reconnect/logout transitions. It
provisions fresh resources for every example and shrink. It is not yet the
general rule-based machine outlined below.

The planned external Hypothesis `RuleBasedStateMachine` models users, HTTP logins,
connections, subscriptions, capabilities and limits. Actions include login,
connect, subscribe, publish, unsubscribe, disconnect/reconnect, logout and password
change/revocation. Check recipient sets, echo/opt-out, user isolation, limits,
revocation and recipient updates. Distinguish an open socket from a ready subscription,
and deliver stale events after replacement connections.

Every attempt, including shrinking, needs a known initial state: fresh accounts
and connections, or a new disposable server when otherwise impossible to isolate.
A fixture scoped to the entire property test is not sufficient by itself.

The existing internal legacy model uses `BTreeMap` for logins/connections and
`BTreeSet` for subscriptions. Its oracle uses set operations, not implementation
selectors or spec predicates. Six scenarios cover auth replay, multiple logins and
subscriptions, reconnect, repeated disconnect, one/all-login revocation, stale
events and pending effects. A property executes 256 fresh sequences of 1–159
commands; every step compares status, state, unique effects and saved-effect
validity, and probes current and old handles. These budgets limit test duration,
not the implementation domain. Extended models add capabilities/targets/snapshots.

## Differential execution

Generate a scenario first, then execute it against both servers under the same
profile and compare normalized observations. Use symbolic clients/logins instead
of random session IDs. Independently assert required properties such as isolation.
Classify differences as test bugs, Rust incompatibilities, reference bugs or
unspecified behavior; do not copy Java behavior automatically.

## Time, concurrency and replay

Start with sequential stateful actions with confirmed completion boundaries;
add concurrent schedules explicitly. Confirm subscriptions and use bounded deadlines.
Do not require a global order across independent senders unless the contract does.
State allowed race outcomes. The current 0.5-second negative-observation window
cannot exclude every delayed message. A random seed does not reproduce OS/network
scheduling: retain actions, inputs and synchronization points.

A versioned JSON corpus and replay are implemented under `tests/corpus/` and
`tests/support/protocol_{scenarios,replay}.py`. The format includes profile,
symbolic identities/actions, Base64 binary inputs and synchronization policy.
Failure reports retain sanitized inputs and normalized observations; credentials
and live IDs are substituted afresh. See [protocol properties](protocol-properties.md)
for the grammar, budgets, shrinking limits and the confirmed Java CRLF defect.
Permanent regressions do not depend on Hypothesis's private database format.

## Next additions

Extend the current Hypothesis generators to a broader independent external state
machine and malformed-wire inputs while preserving per-example isolation and
portable replay. Extend proptest with new semantics and place future fuzz targets
in `server/fuzz/` when implemented.
The separate durable-session and Rust/Java P2P profiles are implemented. Extend
stock-client E2E separately; a signaling test does not
prove WebRTC or client encryption. Split fast checks from longer
property/fuzz runs after measuring runtime and stability. Update pytest discovery
when adding new test directories; do not create empty placeholders in advance.

## Sources

- [Hypothesis stateful testing](https://hypothesis.readthedocs.io/en/latest/stateful.html)
- [Replay and example-database limits](https://hypothesis.readthedocs.io/en/latest/tutorial/replaying-failures.html)
- [proptest state machines](https://proptest-rs.github.io/proptest/proptest/state-machine.html)
- [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html)
