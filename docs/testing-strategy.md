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
| External generated tests | Hypothesis/pytest | Selected, not implemented: data and independent protocol state machine |
| Internal generated tests | Rust/proptest | Implemented: recipient, transition, capability/target/snapshot models and arbitrary CCB1 bytes |
| HTTP/auth integration | Rust, SQLite/Core, Tower | Real backend, middleware and controlled verify/admit/revoke ordering |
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

A versioned JSON corpus with replay is planned under `tests/corpus/`, but the
format and runner are not implemented. Include format version, profile, symbolic
clients/actions and Base64 binary payloads. Substitute fresh test credentials;
never retain real cookies, passwords or run-specific random IDs. Failure reports
should include scenario, tool/server identities, profile and normalized trace.
Permanent regressions must not depend solely on Hypothesis's private database format.

## Next additions

Preserve the current contract while adding Hypothesis generators to `tests/contract/`
and support in `tests/support/`; install/pin Hypothesis when implemented. Add an
independent external state machine, isolation and portable replay. Extend proptest
with semantics and place future fuzz targets in `server/fuzz/` when implemented.
Expand profiles separately for durable sessions, P2P and stock-client E2E; a signaling
test does not prove WebRTC or client encryption. Split fast checks from longer
property/fuzz runs after measuring runtime and stability. Update pytest discovery
when adding new test directories; do not create empty placeholders in advance.

## Sources

- [Hypothesis stateful testing](https://hypothesis.readthedocs.io/en/latest/stateful.html)
- [Replay and example-database limits](https://hypothesis.readthedocs.io/en/latest/tutorial/replaying-failures.html)
- [proptest state machines](https://proptest-rs.github.io/proptest/proptest/state-machine.html)
- [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html)
