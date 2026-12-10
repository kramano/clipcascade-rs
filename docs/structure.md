# Structure and boundaries

See [architecture](architecture.md) for stack decisions and [testing strategy](testing-strategy.md)
for test development. Module boundaries do not imply hand-written replacements
for standard infrastructure: sessions, authentication, transport and storage use libraries.
Current-state integration: [account-policy/P2P review](account-policy-p2p-review.md);
see also the historical [audit](documentation-audit.md). Paths in the component table are relative
to `server/`.

The Cargo workspace contains one package, `clipcascade-rs`, in `server/`.
`Cargo.lock` is committed as an application lockfile. Registry publication is
restricted to crates.io; preparation and publication are separate actions.
The library exports `recipients`, `routing`, `state`, `p2p`, `lockout` and `account_policy`. Their executable bodies
and Verus specifications live in the same files; there is no separate proved copy.

`recipients` selects legacy JSON recipients from an explicit snapshot. `state::Core`
owns login, connection and subscription history, performs synchronous transitions,
builds snapshots and emits `Deliver`/`Close`. The per-user live index, direct target
lookup and cached readiness are described in [user-routing](user-routing.md).
Snapshots no longer scan the entire server. A pure effect-validity check concerns
current core state; `delivery` implements the separate transport-admission boundary.

| Area | Implemented responsibility |
| --- | --- |
| `src/main.rs` | HTTP startup and process shutdown |
| `config` | Environment configuration and private bootstrap file |
| `account_policy`, `account_lifecycle` | Verified pure quota/purge decisions and separate SQLite activity/transaction integration |
| `auth` | axum-login backend, Argon2, roles, SQLite, owner task and Core login binding |
| `http` | Routes, HTML, CSRF/form adapter and library sessions |
| `sessions`, `auth_sessions` | Library memory/SQLite records and serialized durable authorization grants |
| `migrations/` | SQLx accounts, credential versions, session records and grants |
| `assets/` | Browser login adapter and attributed js-sha3 asset |
| `stomp` | Bounded byte framing/encoding for STOMP 1.0/1.1/1.2 |
| `websocket` | Authorized handshake, STOMP JSON/CCB1 commands, capabilities, heartbeats and destinations |
| `legacy` | JSON envelope and wire-size normalization |
| `ccb1` | Bounded envelope parsing and relay of original opaque bytes |
| `routing` | Executable targeted JSON, CCB1 and discovery policy checked by Verus |
| `p2p` | Independent verified peer/routing/quota core used by the network adapter |
| `lockout` | Bounded verified login-attempt policy used before HTTP password verification |
| `login_policy` | Bounded username interner, cleanup scheduling and trusted-IP extraction |
| `p2p_network` | Auth-bound signaling, ordered bounded writers, caps/rate/heartbeat and exact-generation cleanup |
| `delivery` | Bounded writer queues, effects, admission gate and cleanup |

The binary's HTTP/auth, codecs and writer modules are outside the Verus library.
They call the same `Core::register_login`, `revoke_login` and `revoke_user` bodies
as verification. Recipient-update admission checks revision, subscription installation,
Core token and authorization deadlines of all listed peers.

Unit tests live beside implementation modules; internal integration/property models
are in `server/tests/`. Included binary test modules also live in `server/src/`
(`account_session_tests`, `durable_session_tests`, `durable_http_tests` and delivery
test modules); the workflow formats the out-of-line modules explicitly. HTTP/auth
tests exercise real SQLite/backend/middleware
composition. Do not add empty modules or placeholder tests ahead of implementation.

`tests/contract/` specifies observable behavior using the independent client in
`tests/support/client.py` and fixtures registered through `tests/conftest.py`.
`tests/harness/` tests that client and the runners without a server. Default pytest
discovery includes only contract and harness directories, excluding upstream and Rust tests.

`tools/` owns process setup, not assertions that vary by implementation.
Both runners support `--suite http|legacy|extended|all|regressions`; `--http-only`
selects the same `tests/contract -m http`. Regressions separately check correct
behavior violated by Java negotiation, older STOMP versions, readiness and CCB1
handling. HTTP selection does not execute WebSocket cases. The same tests also
accept an external disposable-server URL.

Additional `properties`, `replay` and `baseline` selections and `--replay FILE`
are described in [protocol properties](protocol-properties.md). Both default to
HTTP and always launch the memory/P2S profile. `tools/run_sessions.py` separately
launches Rust/Java restart scenarios in `tests/sessions/` or, with `--mode p2p`,
`tests/p2p_sessions/`. `tools/run_lockout.py` selects shared/security login checks.
`tools/run_account_lifecycle.py` selects the shared lifecycle scenarios in
`tests/account_lifecycle/` or strict quota/name-reuse checks in
`tests/account_lifecycle_regressions/`.
`tools/run_rust_p2p.py` and `tools/run_reference_p2p.py` launch signaling scenarios
in `tests/p2p/` or
check an already configured endpoint. These directories are outside default
pytest discovery and P2S network `all`; see [runner selection](testing-strategy.md#runners-and-profiles).
`all` includes
the generated tests and corpus; Java fails a known CRLF partition property.

`verify_verus.py` installs pinned tools under ignored `target/verus/` and verifies
the library. Pins and archive SHA-256 values are in `tools/verus-toolchain.json`.
Mutation runners copy the real `server/` package, including embedded assets and
migrations, into disposable directories. Runtime witnesses do not use a simplified
core. Logs go to `reports/`; see [verification](verification.md).

`reference/java/upstream/` is an unchanged Git submodule. `manifest.json` pins
source and binary independently; ignored `artifacts/` holds verified JARs. Updating
these pins requires an explicit task and new checks. Do not edit upstream to fix
a Rust failure. `reports/`, `target/`, `.venv/`, caches, `.env*`, runtime data and
databases are ignored. GitHub publication is not required for local development.
