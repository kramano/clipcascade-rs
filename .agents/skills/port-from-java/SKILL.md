---
name: port-from-java
description: Port ClipCascade Java server behavior to Rust while preserving the HTTP/WebSocket/STOMP contract. Use when implementing or reviewing endpoints, protocol, sessions or routing in this repository.
license: BSD-3-Clause; see LICENSE
---

# Porting ClipCascade from Java to Rust

Stay within the requested feature and profile. The goal is an independent Rust
server with a compatible client protocol, not preservation of Java classes,
Spring DI, JPA/H2 or a JNI layer.

## Project references

Commands below run from the repository root. Before changes, read the
[contract](../../../docs/compatibility.md) and [architecture](../../../docs/architecture.md);
for tests, read the [strategy](../../../docs/testing-strategy.md). Inspect actual
code/dependencies: a planned library is not necessarily installed.

- Rust: `server/`; shared scenarios: `tests/contract/`; independent client: `tests/support/`.
- Java: `reference/java/upstream/`; identity: `reference/java/manifest.json`.
  Source and JAR are pinned separately; do not claim a reproducible source-to-JAR
  build without evidence.
- Preserve the reference: do not edit/delete the submodule to make the port pass.
  Changing upstream pins is a separate task.

## Port observable behavior

Trace the endpoint/handler, security filters, conversion and actual delivery.
Compare source, shared tests and disposable Java observations as needed. Record
what must match: status, redirects, cookies/CSRF, payload, recipients, order and errors.

Classify differences: incorrect tests, missing Rust behavior, reference defects or
an unsettled contract. Document justified contract changes. Do not weaken assertions
to pass Rust or automatically copy Java bugs. Shared tests have no server-language
branches, server imports or database reads. Launch differences belong in `tools/`.

Implement a small verifiable slice. Use compatible libraries for infrastructure;
keep custom code focused on ClipCascade rules. The synchronous core emits effects
and network adapters execute them. Do not reproduce Spring with a custom DI container
or actor framework. Internal restructuring is allowed within the external contract.

## Semantic traps

| Area | Check in the actual path |
| --- | --- |
| Strings/bytes | Java UTF-16 units versus Rust UTF-8; emoji, NUL and STOMP byte lengths. CCB1 payload stays opaque. |
| Numbers | Casts, signs, limit boundaries and overflow. Use explicit checked/wrapping semantics; do not depend on debug/release differences. |
| Missing fields | Distinguish absent, null, empty and default; choose `Option` for its actual meaning. |
| Collections | Observable order and identity; Java equals/hashCode and Rust derives may use different fields. |
| Exceptions | Follow framework/catch handlers through to the response. Expected invalid input must not become a panic. |
| Sessions | HTTP logout and open WebSockets have distinct lifecycles. Check revocation, password changes and stale connection events. |

For P2S, account for STOMP versions, partial/multiple frames, `content-length`,
heartbeats, echo/opt-out, capabilities and recipient updates. A forbidden destination
need not produce ERROR/close; require absence of unauthorized delivery. Negative
observations have finite deadlines. Testing only STOMP 1.2 does not establish 1.0/1.1 compatibility.

## Validation and reporting

Run checks appropriate to the changed area. Existing commands include:

```sh
cargo check --workspace --locked
cargo fmt --all -- --check
.venv/bin/python -m pytest tests/harness
.venv/bin/python tools/run_reference.py
.venv/bin/python tools/run_rust.py --suite all
```

Prepare the JAR, Java and Python dependencies as described in the
[README](../../../README.md). Use disposable instances and the same profile;
a non-listening scaffold is not a server test. Do not run account-mutating tests
against real user accounts. Add internal tests/property/fuzz checks as appropriate.
For proof work, read [verus-verification](../verus-verification/SKILL.md); a core proof
does not replace the external contract.

Report behavior changed, profile, actual commands/results, reference deviations
and untested areas. Do not recycle historical counts as fresh results. CPU/RAM
claims require comparable measurements.

## Provenance

Project adaptation dated 2026-12-04, translated and refreshed for publication:
[rewrite-rs/skills, port-from-java](https://github.com/rewrite-rs/skills/blob/66e9ec0e1d0121eb9ec8165135e3bda435719fc6/skills/porting/port-from-java/SKILL.md).
The [BSD-3-Clause license](LICENSE) is retained. External skill dependencies,
JNI planning and assumptions of rich JUnit coverage were removed; project reference,
protocol and independent-test rules were added.
