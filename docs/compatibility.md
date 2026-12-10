# Compatibility rules

After [account-policy/P2P integration](account-policy-p2p-review.md), the implementation includes synchronous legacy/extended Core, HTTP/auth with
SQLite and memory/opt-in durable sessions, authorized STOMP, legacy/targeted JSON, CCB1,
capabilities and recipient updates. See [HTTP/auth](http-auth.md),
[legacy contract](legacy-websocket.md), [extensions](p2s-extensions.md) and
[validation](p2s-validation.md). Core proofs do not imply a network-contract pass.

## Profile and test boundary

The default profile `p2s-memory-sessions` means P2S, built-in routing/broker,
in-memory sessions, 1 MiB message metadata and disabled signup. Rust wire limits allow
2x overhead with 16 MiB hard cap; HTTP body cap 64 KiB is separate. `--profile` selects
expectations, not external-process configuration; unknown profiles fail. Runners
configure their disposable processes appropriately.

Tests receive URL/credentials and use HTTP/WebSocket only: no implementation imports,
server-database reads or Java/Rust branches. Launch differences belong in tools.
P2S runner selections are `http`, `legacy`, `extended`, `all`, `baseline`,
`properties`, `replay` and `regressions`; `all` includes `tests/contract` plus
`tests/harness`, including generated/replay tests. Durable sessions and Rust/Java P2P
use separate runners, not the P2S `all` selection; see
[profiles and commands](testing-strategy.md#runners-and-profiles). Separate regressions assert correct
behavior broken by Java, without skip/xfail or weakened assertions.

Only disposable instances are appropriate: fixtures create/delete contract_* users
and close sockets. Java may retain deleted-user reservations until restart. Source
and release-JAR pins are independent; their reproducible-build relationship is not
established. Do not modify upstream to make a test pass.

Core derives identities/options from authoritative state, emits Deliver/Close and
checks pending-effect currentness. Auth serializes credential-version admission
against revoke; the bounded writer coordinates effect validity with transport
admission through a revision gate.

[Account lifecycle](account-lifecycle-policy.md) adds atomic USER quotas, nullable
activity and opt-in startup purge. Deleted-name reservations are intentionally
replaced by safe immediate name reuse with fresh stable account IDs.

[Account controls](account-session-controls.md) add explicit user/global logout,
rename and enable/disable with shared scenarios and separate Java-defect regressions.
[Generated P2S scenarios and replay](protocol-properties.md) now run alongside the
baseline. Java's full generated run fails a confirmed split-CRLF defect; a passing
`baseline` selection is not a full generated compatibility pass. The independent
[P2P adapter](p2p-network-adapter.md) provides selectable Rust signaling.
Separate [P2P runners](p2p-wire-contract.md) check both implementations.
The canonical sender correction has strict regressions separate from shared
passing tests. [HTTP lockout](http-lockout-integration.md) similarly separates
trusted-IP/unknown-name/capacity corrections from the shared policy. The
[durable profile](durable-sessions.md) now covers restart/crash recovery on Rust
and explicitly configured Java H2 `WRITE_DELAY=0`; memory remains the default.
The [integration review](parallel-integration-review.md) also records Java admitting
a late CONNECT after logout during a cold-start upgrade race. The shared revocation
assertion remains strict; a historical baseline pass does not exclude that race.

## Correctness versus reference behavior

Java is evidence of client-visible behavior, not an unconditional oracle. A difference
alone is not a Rust defect. Check requirements, safety/integrity invariants and actual
client reliance. Error wording and Unicode-account policy need justification.

Do not port confirmed Java bugs. Preserve the reference, document reproduction and
correct behavior, add a Rust regression and explicitly record deviation. A correctness
check failing on Java is reference evidence, not a reason to weaken it, hide failure
or branch on language. Shared compatibility and defect-regression suites have explicit
separate boundaries.

## Covered behavior

| Area | Checks |
| --- | --- |
| HTTP |Health/ping, anonymous denial, login/wrong password, identity, size settings|
| Permissions |Missing/invalid CSRF and forbidden account changes, including absence of effects|
| JSON |Legacy echo, multiple logins, user isolation, Unicode/NUL/empty payload, default type, metadata, targeting|
| Delivery policy |No-self-echo, inclusive receive limits and echo exemption|
| STOMP |Versions, escapes, partial/coalesced frames, order, unauthorized destinations, outgoing heartbeat|
| CCB1/discovery |Ready peers, opaque bytes, no sender/legacy/foreign-user binary delivery, envelopes/limits|
| HTTP sessions |One-login logout; explicit user/global logout; password/name/status/delete revoke; unrelated users survive user-scoped operations; opt-in restart recovery|
| WebSockets |Logout/password/name/status/delete and pre-CONNECT/open-socket revocation; reconnect required after restart|
| Independent client |Binary split boundaries, CRLF, duplicate headers and invalid lengths|

Positive expectations use deadlines. Extended fixtures confirm readiness by recipient
updates; legacy fixtures use clipboard probes without opting into updates. Negative
delivery windows are 0.5s after positive confirmation, not proof of eternal silence.
A forbidden destination need not produce Java ERROR/close; require no unauthorized access.

## Historical HTTP evidence

```sh
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
```

Both select tests/contract -m http. Before review on 2026-12-05, each passed 40 cases,
11 deselected (Java reports/java-80zudbfu/java.xml; Rust reports/rust-http-7qalfe4j/rust.xml).
After form/null/Unicode review additions, both passed 51/51 without skips; see
[HTTP review](http-auth-review.md). Newer counts belong to their own reports.

## Intentional deviations and limits

The [Java comparison](java-comparison.md) collects implementation differences,
reproduced reference defects, service-level probes and source-based corrections.
It distinguishes them from missing features and the unresolved client TLS issue.

Legacy review recorded six regressions passing Rust/failing Java: missing-version
fallback 1.0, unsupported-version ERROR/close through CONNECT and STOMP, internal
literal CR in 1.0/1.1 and ignored SUBSCRIBE 1.0 body. Extended review adds readiness
and UTF-8 CCB1 boundary corrections; see [P2S review](p2s-review.md).

Rust rejects registration/bootstrap names altered by login's edge U+0000..U+0020
trim, because Java can create such accounts but cannot log into them. Router/backend
regressions separately check this intentional fix; [details](http-auth-review.md#java-bugs-are-not-the-contract).
Selected odd public responses, such as 400 Forbidden for a particular admin operation,
remain intentional compatibility choices. Changes require an explicit contract decision.

Expectations come from pinned API/source and independent requirements, not automated
snapshotting of every Java response. Cookies/session IDs/timestamps, JSON key order
and implementation version are normalized rather than compared literally.

[Stock Linux package P2P E2E](p2p-client-e2e.md) records encrypted text, images and files
between two isolated X11 containers, including transfer with the server suspended.
Its test-only TLS dependency pins and local bridge/host-candidate limits are explicit.
Physical-host/NAT/TURN/mobile/public-TLS coverage is not established.

Coverage is not the full API: external broker,
CAPTCHA/signup, full admin matrix, public ACME, mobile clients and sustained
production load remain outside established claims. The bounded Compose/TLS/proxy
gates are described in [container review](docker-compose-review.md). [Desktop E2E](desktop-e2e.md)
and [benchmarks](performance.md) cover specified clients/workloads only. Server
contract tests preserve opaque bytes; only separate E2E can establish client encryption
interoperability. See [future test strategy](testing-strategy.md).

See the [remaining Java feature plan](remaining-java-port.md) for the source-based
inventory, delivery order, endpoint groups and explicit exclusions.

Sources: [pinned API](https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Server/API.md),
[pytest selection](https://docs.pytest.org/en/stable/how-to/usage.html),
[websocket-client](https://websocket-client.readthedocs.io/en/latest/examples.html).
