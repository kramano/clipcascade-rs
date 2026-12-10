# clipcascade-rs

An independent Rust implementation of the [ClipCascade](https://github.com/Sathvik-Rao/ClipCascade)
P2S/P2P signaling server. It preserves the client protocol while using its own architecture:
Axum/Tokio for networking, SQLite for accounts, library-managed sessions, and a
synchronous routing core checked by [Verus](https://github.com/verus-lang/verus).

**Experimental, single-process server; P2S by default, optional P2P signaling.** Implemented: HTTP authentication and
CSRF, account administration, WebSocket/STOMP 1.0/1.1/1.2, legacy and targeted
JSON, CCB1 binary relay, capabilities, recipient discovery and session revocation.
Opt-in SQLite HTTP sessions support restart recovery with persisted revocation;
clients must reconnect sockets. Process-crash tests do not establish power-loss durability.
HTTP lockout/trusted proxies and the P2P signaling adapter are integrated.
Remaining Java features include signup/CAPTCHA,
admin read APIs exposing the stored metadata, the full browser UI and optional deployment profiles.
Rust currently supports one application process. This is not an official
ClipCascade release. The library API is internal and unstable.

Current integration: [account policy/P2P review](docs/account-policy-p2p-review.md);
previous [HTTP/P2P/documentation review](docs/http-p2p-docs-review.md).
The [documentation audit](docs/documentation-audit.md) preserves its separate
`c125bd0` baseline and historical evidence.

The [remaining Java feature plan](docs/remaining-java-port.md) lists the missing
functions and their acceptance criteria. Multi-node support is a separate Rust
limitation, not a claim that the Java reference implements a complete cluster.
See [Rust versus Java](docs/java-comparison.md) for implementation differences,
confirmed reference defects corrected in Rust, and the evidence behind each claim.

Account enable/disable, rename and explicit user/global session revocation are
implemented; see [account controls](docs/account-session-controls.md). The
[P2P adapter](docs/p2p-network-adapter.md) supports authenticated signaling,
canonical sender identity, caps/rate/heartbeat and session revocation.
[HTTP login policy](docs/http-lockout-integration.md) enforces the verified policy
before hashing and serializes successful admission. Trackers reset on restart,
including durable-session mode. [Account lifecycle policy](docs/account-lifecycle-policy.md)
adds activity metadata, an atomic regular-user cap and opt-in startup purge.
[Stock Linux package E2E](docs/p2p-client-e2e.md) records encrypted P2P transfers
between isolated X11 containers, with explicit test-runtime pins and network limits.
Signaling checks alone do not prove WebRTC transfer.

## Install with Docker Compose

Use the [Docker Compose guide](docs/docker-compose.md) for local loopback,
bundled HTTPS or an existing proxy. Build the image from this clone: GHCR images
have not been published. The guide covers private bootstrap files, persistent
SQLite data, P2S/P2P selection and stopped backup/restore. See the
[container integration evidence](docs/docker-compose-review.md) for tested scope.

## Build and run

Requires Rust 1.100.0. Java, Python and the standalone Verus verifier are **not**
required to build or run the Rust server.

```sh
cargo build --release --locked
cargo install --path server --locked
```

No crates.io release has been published by this project yet. The prepared package
and executable are both named `clipcascade-rs`.

To start a disposable local instance, create a private password file containing
exactly the desired bootstrap password (a trailing newline is part of it), then:

```sh
chmod 600 /path/to/bootstrap-password
CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=/path/to/bootstrap-password clipcascade-rs
```

The default address is `127.0.0.1:8080`; the default database is
`sqlite://clipcascade.sqlite` in the current directory. Bootstrap creates `admin`
only in an empty database. Sessions default to memory and expire on restart.
Set `CLIPCASCADE_SESSION_PERSISTENCE_ENABLED=true` for
[SQLite session persistence](docs/durable-sessions.md); run one process per database.
Set `CLIPCASCADE_P2P_ENABLED=true` to select P2P signaling instead of P2S.
See the [crate README](server/README.md) for environment variables and
[HTTP/auth](docs/http-auth.md) for endpoint, expiry and revocation semantics.
The binary reads environment variables; it has no CLI option parser or `--help`
mode. It serves plain HTTP/WebSocket: HTTPS requires a separate TLS terminator.
`CLIPCASCADE_COOKIE_SECURE=true` sets the cookie flag; it does not enable TLS.

Clipboard AES-GCM encryption and PBKDF2 key derivation happen on the clients.
Authentication separately sends a SHA3-512 wire credential, which Rust stores
as a salted Argon2id hash. Opaque relay checks do not prove client encryption;
see [the security boundary](docs/architecture.md#cryptography-and-transport).

## What has been checked

- The same Python black-box contract runs against disposable Java and Rust servers.
  Tests do not import server code, read its database or branch on its language.
- Rust scenario and property tests compare routing and state transitions with
  independent models. Network and controlled writer tests cover the async boundary.
- Verus checks the actual executable bodies of the synchronous core, including
  recipient selection and state invariants. It does **not** verify HTTP middleware,
  parsers, SQLite, Tokio or network delivery.
- The unchanged official macOS desktop client was exercised with synthetic text,
  images and files. See the [desktop report](docs/desktop-e2e.md) for exact client
  identity, directions checked and limitations.
- [Stock Linux P2P clients](docs/p2p-client-e2e.md) exchanged encrypted text,
  images and files on a local container bridge. Test-only TLS dependency pins,
  the Java control and the limits of this evidence are recorded explicitly.
- [Compose checks](docs/docker-compose-review.md) cover native amd64/arm64 builds,
  local TLS/proxy profiles, sessions and stopped backup/restore; public ACME is
  not established by those tests.
- [Java/Rust measurements](docs/performance.md) and [routing A/B measurements](docs/routing-performance.md)
  record specific commits and workloads. They are not a universal language comparison.

Latest recorded integration review: [account policy and P2P](docs/account-policy-p2p-review.md).
Previous integration review: [completed tasks](docs/completed-tasks-review.md).
Earlier implementation/review evidence: [P2S review](docs/p2s-review.md) and
[user-routing review](docs/user-routing-review.md). Historical reports keep their
original counts, commits and artifact identifiers; they are not fresh runs of
this publication branch. Source paths and old executable names inside recorded
logs are preserved for reproducibility.

Java is a source of observed behavior, not an unconditional correctness oracle.
Confirmed reference defects are documented and tested separately rather than
copied or hidden with weaker assertions. See [compatibility](docs/compatibility.md).

## Repository map

| Path | Purpose |
| --- | --- |
| `server/` | Rust package, binary, core library, migrations and embedded assets |
| `server/src/{recipients,routing,state,p2p,lockout,account_policy}.rs` | Synchronous production core and adjacent Verus specifications; network adapters are checked separately |
| `server/tests/` | Independent runtime/property models of the core |
| `tests/contract/` | Shared HTTP, legacy STOMP and extended P2S network contract |
| `tests/sessions/`, `tests/p2p/` | Separate restart/session and shared Rust/Java P2P profiles |
| `tests/account_lifecycle/`, `tests/account_lifecycle_regressions/` | Shared account policy and strict quota/name-reuse integrity checks |
| `tests/regressions/` | Correct-behavior checks exposing confirmed Java defects |
| `tests/support/`, `tests/harness/` | Independent client, fixtures and runner self-tests |
| `reference/java/` | Pinned manifest, unchanged upstream submodule and ignored JAR cache |
| `tools/` | Disposable server runners, verification, mutation and measurement tools |
| `docs/` | Contracts, architecture, evidence and explicit limitations |
| `.agents/skills/` | Project-specific porting, verification and explanation workflows |
| `reports/`, `target/` | Ignored local reports and build/tool artifacts |

Detailed [component boundaries](docs/structure.md), [architecture](docs/architecture.md),
[testing strategy](docs/testing-strategy.md), [verification](docs/verification.md),
[contribution guide](CONTRIBUTING.md) and [release preparation](docs/releasing.md).

## Development checks

Run from the repository root. Install Python 3.9+ (preferably 3.11+ with OpenSSL)
and Node.js for the harness and browser SHA3 asset checks. Java 21+ is needed only
for the reference server. These base checks do not require Docker; Compose and
the isolated Linux client E2E checks do.

```sh
python3 -m venv .venv
.venv/bin/python -m pip install -r requirements-test.txt
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
node tools/check_login_asset.cjs
.venv/bin/python -m pytest tests/harness
.venv/bin/python tools/run_rust.py --suite all
.venv/bin/python tools/run_rust.py --suite regressions
.venv/bin/python tools/check_http_lifecycle.py
```

`run_rust.py` and `run_reference.py` default to `--suite http`; `--http-only`
aliases it. Other selections are `legacy`, `extended`, `all`, `regressions`,
`properties`, `replay` and `baseline`; `--replay FILE` selects a portable corpus.
The Rust-only `--interactive` mode keeps a disposable P2S server until Enter.
These two runners always configure memory/P2S; they have no `--profile` switch.
The separate runners below configure durable sessions and Rust/Java P2P.
The Rust runner builds the workspace, creates a private temporary password file
and SQLite database, waits for `/health`, runs the selected tests and checks clean
shutdown. Reports are kept in new `reports/rust-*` directories; credentials are
not written to report metadata. Use only disposable servers: fixtures create and
delete `contract_*` accounts. Missing `--base-url` is an error, not a test skip.

The same contract can run against an already running disposable server:

```sh
export CC_TEST_ADMIN_PASSWORD='password-of-disposable-test-admin'
.venv/bin/python -m pytest tests/contract -m http \
  --base-url http://127.0.0.1:8081 --admin-user admin \
  --profile p2s-memory-sessions --junitxml reports/http.xml
```

`--profile` selects expectations; it does not configure an external server.
Negative delivery observations use a bounded 0.5-second window and do not prove
that no arbitrarily late delivery can occur. Hypothesis generates bounded wire
inputs and lifecycle scenarios with [portable JSON replay](docs/protocol-properties.md).
A general protocol state machine, malformed-wire fuzzing and cargo-fuzz remain
future work.

## Separate session, P2P and account-policy profiles

After the Python/reference prerequisites below:

```sh
.venv/bin/python tools/run_sessions.py --server rust
.venv/bin/python tools/run_sessions.py --server java
.venv/bin/python tools/run_reference_p2p.py --suite all
.venv/bin/python tools/run_rust_p2p.py --suite all
.venv/bin/python tools/run_sessions.py --server rust --mode p2p
.venv/bin/python tools/run_lockout.py --server rust
.venv/bin/python tools/run_lockout.py --server rust --suite regressions
.venv/bin/python tools/run_account_lifecycle.py --server rust
.venv/bin/python tools/run_account_lifecycle.py --server java
.venv/bin/python tools/run_account_lifecycle.py --server rust --suite regressions
```

The session runner owns restartable disposable processes; Java uses H2
`WRITE_DELAY=0` explicitly. The two P2P launchers start the selected implementation. Their `all`
selection includes fixed/generated/replay/heartbeat tests; capacity, rate and
known-defect race/regression selections are separate. Neither runner is included
in the P2S runner’s `all` network selection. Lockout and account lifecycle also
have separate runners; their strict regressions are expected to fail on Java.
See the
[profile and CLI table](docs/testing-strategy.md#runners-and-profiles),
[durable sessions](docs/durable-sessions.md) and [P2P contract](docs/p2p-wire-contract.md).

## Java reference

```sh
git submodule update --init --recursive
.venv/bin/python tools/fetch_reference.py
.venv/bin/python tools/run_reference.py --suite all
```

The generated suite currently exposes a confirmed Java CRLF stream-partition
defect, so Java `--suite all` is expected to fail rather than hide that mismatch.
Use `--suite baseline` for the scenario/harness subset, `--suite properties` for
generated cases, or `--replay tests/corpus/p2s-v1-boundaries.json` for the shared
portable corpus. These are explicit selections, not equivalent full-suite passes.
The baseline also retains a strict pre-CONNECT revocation check that exposed a
cold-start race in Java; see the [integration review](docs/parallel-integration-review.md).

The source is pinned to `2f027d88b2a6b4f77d2b100840072df17343d3d8`.
The `v3.5.1` release JAR is pinned independently in `reference/java/manifest.json`:
`ClipCascade-Server-JRE_21.jar`, stored locally as
`reference/java/artifacts/ClipCascade-Server-v3.5.1.jar`, SHA-256
`9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
A reproducible build of that JAR from that commit has **not** been established.

The fetcher verifies existing files and installs downloads only after checksum
verification. The runner rechecks the checksum, uses a temporary database and
loopback port, and records JUnit, server logs and reference identity under
`reports/java-*`. `--jar PATH` accepts another location for the same pinned JAR.
`run_reference.py` uses P2S with the built-in broker, in-memory sessions, a 1 MiB limit
and signup disabled. `--suite regressions` intentionally exposes reference defects
and is a separate failing suite on Java.

## Formal verification

```sh
python3 tools/verify_verus.py --install
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
python3 tools/check_extended_mutations.py
python3 tools/check_p2p_mutations.py
python3 tools/check_lockout_mutations.py
python3 tools/check_account_policy_mutations.py
```

Installation downloads the pinned official Verus archive, checks its SHA-256 and
installs the matching Rust toolchain. Subsequent verification is offline. Pins
and supported targets are in `tools/verus-toolchain.json`. Mutation checks run in
disposable copies and require both a runtime witness and rejection by the intended
proof obligation. See [verification](docs/verification.md) and
[extended properties](docs/p2s-verification.md) for assumptions and proof boundaries.

## Project skills

[AGENTS.md](AGENTS.md) routes relevant tasks to:

- [port-from-java](.agents/skills/port-from-java/SKILL.md): preserve the external
  contract while keeping the reference unchanged.
- [verus-verification](.agents/skills/verus-verification/SKILL.md): verify executable
  core code with explicit assumptions and non-vacuous specifications.
- [explain-diff-html](.agents/skills/explain-diff-html/SKILL.md): on request, produce
  a standalone explanation with diagrams and a quiz, outside the checkout.

Skill provenance and retained BSD/MIT notices are included alongside their files.
Installing a skill does not install Verus or run any checks.

## License and provenance

**GNU GPL version 3 only (`GPL-3.0-only`)**; see [LICENSE](LICENSE).
Copyright (C) 2026 Rust ClipCascade contributors.

This independent port is based on GPLv3 ClipCascade by Sathvik Rao Poladi.
The Rust implementation, proofs, adapters, tests and measurement tools were
developed in November–December 2026. The upstream reference remains unchanged.
See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for attribution and separate
licenses. The source crate includes its own GPL license and asset notices.
