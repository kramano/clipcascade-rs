# HTTP, authentication and sessions

The HTTP stage lives in the `clipcascade-rs` binary: Axum/Tokio, SQLite,
axum-login, library session stores and real Core login registration. The library
contains the synchronous verified core; binary modules have no alternative core
body. [Legacy WebSocket](legacy-websocket.md) and [P2S extensions](p2s-extensions.md)
were implemented in later stages. Historical HTTP results below remain dated evidence.
Accounts persist in SQLite. HTTP sessions default to memory; opt-in
[durable sessions](durable-sessions.md) retain valid cookies across restart and
persist revocation. Historical results below describe their original profiles.

Current route/config claims include the [HTTP/P2P integration](http-p2p-docs-review.md),
not the historical HTTP-stage counts. Login enforces the
[process-local policy](http-lockout-integration.md) before password hashing.
Unknown/disabled names also accrue bounded history; account versions are rechecked
before a one-use success ticket can reset history and admit a session.

## Routes and observable responses

Except health/ping, login/logout pages and two JS assets, listed GET routes require
authentication; anonymous access redirects `302 /login`. Common tests fix response
bodies and significant redirects.

| Route | Contract |
| --- | --- |
| `GET /health`, `GET /ping` | `200 OK`, bodies `OK` / `pong` |
| `GET /login` | HTML form, anonymous session, hidden `_csrf`, browser SHA3-512 |
| `POST /login` | URL-encoded username, password (SHA3-512 hex), CSRF; success `302 /`, failure `302 /login?error` |
| `GET /logout` | Confirmation form with `_csrf`; no revocation yet |
| `POST /logout` | CSRF; revoke one login, clear session, `302 /login?logout` |
| `GET /assets/js/sha3.min.js`, `GET /assets/js/login.js` | Public embedded browser login assets |
| `GET /` | Minimal private page, not a full administration UI |
| `GET /whoami` | Username and role `USER` or `ADMIN` |
| `GET /validate-session` | `200`, body `OK` |
| `GET /server-mode` | `{"mode":"P2S"}` by default, `{"mode":"P2P"}` when enabled |
| `GET /stun-url` | Empty URL in P2S; configured STUN URL in P2P |
| `GET /max-size` | `{"maxsize":1048576}` in bytes for 1 MiB configuration |
| `GET /max-message-size` | `{"maxmessagesize":1}` in MiB |
| `GET /csrf-token` | `token`, `headerName: "X-CSRF-TOKEN"`, `parameterName: "_csrf"` |
| `GET /p2psignaling` | Authenticated/origin-checked P2P upgrade; disabled mode returns 404 for a valid upgrade request |
| `PUT /admin/unlock-user` | Admin+CSRF; `200 User unlocked successfully`, or `400 Invalid user or operation failed`; normal USER receives `400 Forbidden` |
| `GET /clipsocket` | Authenticated/origin-checked P2S WebSocket upgrade; see [STOMP contract](legacy-websocket.md) |
| `GET /clipbinary/recipients` | Authenticated same-user recipient snapshot; see [discovery](p2s-extensions.md) |
| `DELETE /logout-session` | Revoke all caller logins |
| `DELETE /admin/logout-user-session` | Admin JSON username; revoke all target-account logins |
| `DELETE /admin/logout-all-sessions` | Admin revokes all accounts, including caller |
| `PUT /admin/toggle-user-status` | Admin JSON username/enabled; set status and revoke target logins |
| `PUT /admin/update-username` | Admin JSON oldUsername/newUsername; rename and revoke target logins |
| `POST /admin/register-user` | Admin creates USER from JSON username/password/role/enabled; `200 User registered successfully` |
| `DELETE /admin/delete-user` | Admin deletes USER by JSON username; `200 User deleted successfully`; revoke all account logins |
| `PUT /update-password` | JSON newPassword; update own password and revoke all own logins; `200 Password updated successfully` |
| `PUT /admin/update-user-password` | Admin JSON username/newPassword; same response and target revocation |

Administrative passwords also use SHA3-512 hex. SQLite stores a library-generated,
randomly salted Argon2id PHC hash of that value. Raw passwords are used only for
bootstrap and the browser form. BCrypt import is not implemented.

For administrative register/delete/password/name/status mutations, a normal user receives Java's
unusual `400 Forbidden`. The explicit admin logout routes instead return
`403 Forbidden`; [account controls](account-session-controls.md) documents their
success bodies and input rules. Unsafe methods require CSRF before effects.
Creating ADMIN returns `400 Role must be user`; deleting admin returns
`400 admin user cannot be deleted`. Disabled users cannot log in. Login is
case-sensitive, trims Java `String.trim` edge characters U+0000..U+0020 and uses
the first duplicate form value. Missing credentials cause ordinary login failure.
Duplicate account detection uses uppercase names, including `Straße`/`STRASSE`
and `σ`/`ς`, matching the selected Java IgnoreCase/UPPER behavior. Deleted and
renamed-away names are immediately reusable after durable revocation; stable
account IDs prevent old-cookie aliasing. See [account lifecycle](account-lifecycle-policy.md).
The mutation subset is implemented; user-list,
metadata/tracker, pagination and statistics APIs are still absent. Signup/CAPTCHA remains absent. P2P and P2S socket routes are mode-exclusive. Unmatched authenticated GET
requests reach the 404 fallback; anonymous requests pass through the login redirect.
Axum supplies HEAD for GET routes; this table lists explicit application methods.

Canonical usernames are limited to 1024 UTF-8 bytes. Trackers reset even when
HTTP sessions are durable; unlock is explicit and does not revoke existing logins.
Registration/bootstrap reject names changed by login normalization, an intentional
fix for Java's creation of inaccessible accounts. Login still accepts edge trim
characters around a valid name; see [review](http-auth-review.md#java-bugs-are-not-the-contract).

## Sessions and CSRF

`JSESSIONID` uses `Path=/`, `HttpOnly`, `SameSite=Lax` and configurable Secure.
Login rotates session ID and removes the old CSRF token. Replaying an anonymous
cookie does not authorize access. Live cookies are browser-session cookies without
Max-Age/Expires, independent of server inactivity TTL. A library cookie parser
removes browser expiry only for nonempty JSESSIONID; logout removal retains deletion attributes.

The CSRF library generates/stores/checks tokens. An adapter promotes URL-encoded
`_csrf` into the validation header; an explicit header takes precedence. JSON uses
`X-CSRF-TOKEN`. Safe GET/HEAD/OPTIONS do not automatically allocate tokens; only
login/logout pages and `/csrf-token` need them. Cookieless health/ping/assets do
not allocate anonymous sessions. There is no custom token cryptography.

Missing/invalid authenticated CSRF returns 403 before effects; anonymous failures
preserve Java's `302 /login`. After password change/deletion, first use of a revoked
session redirects to `/login?expired`, then ordinary `/login`.

## Revocation and concurrency

One Tokio owner holds account registry/Core, with a 128-command mailbox and one
local SQLite connection. It awaits SQLite only, never client responses or hashing.
Argon2 runs via `spawn_blocking` outside it, limited to four concurrent hash/verify jobs.

Login snapshots immutable account ID and `credential_version`, verifies outside
the owner, then rechecks existence, enabled state and version before admission.
An old password result completing after a change cannot create a login. Only
admission allocates a non-wrapping AuthEventId. axum-login stores an opaque grant
token; principal loading resolves a process-local LoginId and rechecks registry
and Core validity. Durable mode also checks the persisted grant/account version.

Password/name/enabled-status changes and deletion complete durable SQL first,
then synchronously revoke Core logins/update registry, then acknowledge. No next command or network I/O
intervenes. SQL failure does not revoke valid logins. Accepted mutations finish
even if the HTTP waiter is canceled. Actor permissions are rechecked inside the
owner after hash work.

`POST /logout` revokes one LoginId. Explicit self/user logout and password/name/
status/deletion mutations revoke all affected-account logins; global logout revokes
every account, including the administrator. Durable mode records grant/version
revocation before reply; see [commit boundaries](durable-sessions.md#authorization-and-linearization).
Admission after the revocation barrier rejects the old login. Previously admitted
responses may finish later; bytes cannot be recalled. Writer `start_send` uses a
[revision gate](legacy-delivery-internals.md) against revocation.

Registry deadlines are checked on access and by periodic expiry; MokaStore reclaims
expired memory records, and durable mode runs SQL session/grant cleanup. In memory
mode, restart discards sessions and old Core together, so old cookies
cannot address new LoginIds. Durable mode restores fresh Core bindings from
authorized grants. Multiple processes sharing this SQLite, external database edits
and distributed revocation are unsupported.

## Configuration and bootstrap

| Variable | Default / meaning |
| --- | --- |
| `CLIPCASCADE_MAX_USER_ACCOUNTS` | `-1`; unlimited USER accounts; zero denies creation; ADMIN excluded |
| `CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS` | `-1`; disabled; nonnegative inactivity age at startup only |
| `CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS` | Unset; optional nonnegative epoch-second cutoff, exclusive with enabled timeout |
| `CLIPCASCADE_BIND` | `127.0.0.1:8080` |
| `CLIPCASCADE_DATABASE_URL` | `sqlite://clipcascade.sqlite` |
| `CLIPCASCADE_BOOTSTRAP_USERNAME` | `admin` |
| `CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE` | Raw password file for an empty database, never a process argument |
| `CLIPCASCADE_COOKIE_SECURE` | `false`; Secure cookie attribute only; does not enable HTTPS |
| `CLIPCASCADE_SESSION_PERSISTENCE_ENABLED` | `false`; opt-in SQLite session persistence |
| `CLIPCASCADE_SESSION_TTL_SECONDS` | `31557600`; valid range `1..=315576000` |
| `CLIPCASCADE_MAX_MESSAGE_SIZE_MIB` | `1`; metadata plus 2x wire overhead, 16 MiB transport hard cap |
| `CLIPCASCADE_ALLOWED_ORIGINS` | `*`, or comma-separated exact WebSocket origins |
| `CLIPCASCADE_P2P_ENABLED` | `false`; select P2P signaling instead of P2S |
| `CLIPCASCADE_P2P_STUN_URL` | `stun:stun.l.google.com:19302`; advertised to clients |
| `CLIPCASCADE_MAX_WS_GLOBAL_CONNECTIONS` | `-1`; unlimited P2P peers, or a nonnegative cap |
| `CLIPCASCADE_MAX_WS_CONNECTIONS_PER_USER` | `-1`; unlimited P2P peers per account, zero denies all |
| `CLIPCASCADE_P2P_SIGNALING_RATE_LIMIT_PER_SEC` | `-1`; nonpositive disables, positive rate up to u32 maximum |
| `CLIPCASCADE_MAX_UNIQUE_IP_ATTEMPTS` | `15`; distinct IP threshold per username |
| `CLIPCASCADE_MAX_ATTEMPTS_PER_IP` | `30`; triggering attempt may still verify |
| `CLIPCASCADE_LOCK_TIMEOUT_SECONDS` | `60`; base duration |
| `CLIPCASCADE_LOCK_TIMEOUT_SCALING_FACTOR` | `2`; IP escalation multiplier |
| `CLIPCASCADE_LOCKOUT_MAX_USERS` | `4096`; positive, at most 65536 |
| `CLIPCASCADE_LOCKOUT_MAX_IPS` | `16384`; positive, at most 262144 |
| `CLIPCASCADE_LOCKOUT_RETENTION_SECONDS` | `86400`; idle history retention |
| `CLIPCASCADE_TRUSTED_PROXIES` | Empty; at most 64 exact IPs; only trusted peers may supply X-Forwarded-For |

The binary has no CLI option parser or help-only mode. `main.rs` binds plain HTTP;
HTTPS/wss requires an external TLS terminator. Client PBKDF2/AES-GCM is separate
from SHA3-512 login credentials and Argon2id storage; see
[cryptography and transport](architecture.md#cryptography-and-transport).

Bootstrap only runs with an empty user table and never resets an existing admin.
The password file must be regular, nonempty UTF-8, at most 4096 bytes, and on Unix
inaccessible to group/others. **Every UTF-8 byte counts, including spaces/newlines.**
The runner writes without a trailing newline. `getpass` and `os.open(..., 0o600)`
can avoid shell-history exposure. SQL statement logging is disabled; bootstrap
errors/logs do not reveal credentials. A manually started server does not delete
the supplied file.

```sh
.venv/bin/python tools/run_rust.py --http-only
```

The runner builds, creates a private temporary directory, random password/file 0600,
SQLite database and loopback listener, waits for health, tests and sends SIGTERM.
It checks process exit/forced kill and removes database/secrets. Logs, JUnit and
metadata remain under `reports/rust-http-*`; metadata includes binary/lockfile
hashes and HEAD, but not cookies/passwords.

SIGINT/SIGTERM stops accepting connections and allows 10 seconds for HTTP drain,
then cancels remaining handlers, including incomplete bodies. Accepted mutations
continue; shutdown queues behind them and closes SQLite. This is a drain deadline,
not a total process-exit bound: SQLite/hash work may extend exit.

The original lifecycle runner checked five actual-process cases: occupied port
without database creation, required empty-database bootstrap, unsafe-file rejection,
bootstrap/login with normal SIGTERM and a stalled body after the 10-second drain.
The last waits for observed `100 Continue`, not a guessed sleep. Logs are checked
for raw password and wire digest leakage. Later stages add socket lifecycle cases.

## Pinned dependencies and checks

Rust 1.100.0 matches Verus. Cargo.lock pins the graph; key manifest versions use `=`:
Tokio 1.54.1, Axum 0.8.9, Tower 0.5.3, tower-sessions 0.15.0, MokaStore 0.16.0,
axum-login 0.19.0, CSRF 0.1.4, SQLx 0.9.1/SQLite, Argon2 0.6.0, SHA3 0.12.0.
See [architecture](architecture.md) for primary documentation links.

```sh
.venv/bin/python tools/run_reference.py --http-only
.venv/bin/python tools/run_rust.py --http-only
.venv/bin/python tools/check_http_lifecycle.py
.venv/bin/python -m pytest tests/harness
node tools/check_login_asset.cjs
cargo check --workspace --locked
cargo build --workspace --locked
cargo test --workspace --locked
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 tools/verify_verus.py
python3 tools/check_verus_mutations.py
python3 tools/check_state_mutations.py
```

For an existing disposable server, supply `CC_TEST_ADMIN_PASSWORD` in the environment:

```sh
.venv/bin/python -m pytest tests/contract -m http \
  --base-url http://127.0.0.1:8080 --admin-user admin \
  --profile p2s-memory-sessions --junitxml reports/http.xml
```

On 2026-12-05 before independent review, both servers passed 40 HTTP cases with
11 explicitly deselected WebSocket cases: Java `reports/java-80zudbfu/java.xml`
(60.23 s), Rust `reports/rust-http-7qalfe4j/rust.xml` (101.03 s, clean exit).
These timings are not benchmarks. Other results: three independent node:crypto
SHA3 vectors (including Unicode/NUL), five lifecycle cases, 30 whitespace/Unicode
cases compared with Java isBlank/trim on OpenJDK 25.0.2, 35 Rust tests (20 core,
10 auth, 5 router), clean check/build/fmt/Clippy, Verus 66/0 and seven mutation
witnesses/proof rejections. Mutation reports:
`reports/verus-mutations-4a4dftiz/summary.json` and
`reports/state-mutations-d5yxr34m/summary.json`.

MokaStore was chosen because expiry reclaims records, unlike MemoryStore's load
filter alone. Active-session capacity eviction is not configured; Core retains
identity history. A 64 KiB HTTP body limit, mailbox bound and hash limit do not
replace process budgets, rate limiting or load validation. This stage alone did
not establish full API, stock-client or WebSocket compatibility.

Java sources are SecurityConfiguration, ClipCascadeController, FacadeUserService
and SessionService under the pinned backend package. Source/JAR pins are independent;
a reproducible build between them is not established.

## Independent review

The initial review fixes yielded 51 HTTP cases per server, 39 Rust tests and 19
harness checks. Cancellation, concurrent login/logout and runner failures were added.
See [review history](http-auth-review.md) for exact revisions/results and subsequent
inaccessible-name regressions. Runners reject skipped/incomplete JUnit, unexpected
child exits and forced kill, and do not inherit `PYTEST_ADDOPTS`.
