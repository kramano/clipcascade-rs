# clipcascade-rs

A Rust implementation of the ClipCascade P2S/P2P signaling server, with a synchronous routing
core whose executable bodies are also checked by Verus. This is an independent
port of [ClipCascade](https://github.com/Sathvik-Rao/ClipCascade) by Sathvik Rao
Poladi, not an official upstream release.

Implemented: HTTP login/CSRF, SQLite users, memory or opt-in SQLite sessions, WebSocket/STOMP,
legacy and targeted JSON, CCB1 binary relay, capabilities and recipient updates.
Account controls include rename, enable/disable and explicit user/global logout.
Optional P2P signaling includes bounded writers, heartbeat, caps and rate limits.
HTTP login enforces process-local lockout and trusted-proxy IP extraction.
Account lifecycle includes activity metadata, an atomic USER cap and opt-in startup purge.
Stock Linux clients have exchanged encrypted text, images and files over WebRTC
on a local container bridge, with documented test-only dependency pins. Physical-host,
NAT/TURN/mobile coverage and production readiness are not established. See the
[client evidence](https://github.com/kramano/clipcascade-rs/blob/main/docs/p2p-client-e2e.md)
and [Java comparison and corrected defects](https://github.com/kramano/clipcascade-rs/blob/main/docs/java-comparison.md).
Verus checks
the synchronous core, not the parsers, database or asynchronous network adapters.
The library API is internal to this experimental server and is not yet stable.

## Build and run

Requires Rust 1.100.0 or later. From this source package:

```sh
cargo build --release --locked
```

Java and the standalone Verus verifier are not required to build the Rust server.
The repository contains the separate Java comparison and formal verification tools.
No crates.io release has been published by this project yet. For a local install,
run `cargo install --path . --locked` from the `server/` directory or the extracted
source package.

Once a registry release exists, install with `cargo install clipcascade-rs --locked`.
This command is not yet a verified registry installation.

This description includes the account-policy and P2P review integrated on 2026-12-10.
The executable is `clipcascade-rs`. It has no CLI option parser: `--help` is not
a help mode and must not be used as a harmless inspection command. Configure it
using environment variables:

| Variable | Default / meaning |
| --- | --- |
| `CLIPCASCADE_BIND` | `127.0.0.1:8080` |
| `CLIPCASCADE_DATABASE_URL` | `sqlite://clipcascade.sqlite` |
| `CLIPCASCADE_BOOTSTRAP_USERNAME` | `admin` |
| `CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE` | Required to bootstrap an empty database; path to a private UTF-8 password file |
| `CLIPCASCADE_COOKIE_SECURE` | `false`; sets the Secure cookie attribute, not an HTTPS listener |
| `CLIPCASCADE_ALLOWED_ORIGINS` | `*`; or comma-separated exact WebSocket origins; absent Origin is allowed for native clients |
| `CLIPCASCADE_MAX_MESSAGE_SIZE_MIB` | `1`; positive u32 integer MiB; wire limit allows 2x overhead, capped at 16 MiB |
| `CLIPCASCADE_SESSION_PERSISTENCE_ENABLED` | `false`; opt into SQLite sessions and restart recovery |
| `CLIPCASCADE_SESSION_TTL_SECONDS` | `31557600`; inactivity TTL, range `1..=315576000` |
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
| `CLIPCASCADE_MAX_USER_ACCOUNTS` | `-1`; unlimited regular accounts, or a nonnegative cap; enabled and disabled USER accounts count, ADMIN does not |
| `CLIPCASCADE_ACCOUNT_PURGE_BEFORE_SECONDS` | Unset; opt into startup purge with an explicit nonnegative Unix epoch cutoff |
| `CLIPCASCADE_ACCOUNT_PURGE_TIMEOUT_SECONDS` | `-1`; any negative value disables; nonnegative seconds compute a startup cutoff; mutually exclusive with an explicit cutoff |

All lockout numbers must be positive. Tracker state is process-local even with
durable sessions; saturation denies new histories rather than evicting protection.
Canonical usernames are bounded to 1024 UTF-8 bytes. Trusted proxies must append
or regenerate the real incoming chain. See repository documents
`docs/http-lockout-integration.md` and `docs/p2p-network-adapter.md` for the exact
thresholds, proxy parsing, queue budgets and close semantics.

Purge removes USER accounts whose known activity is strictly older than the
cutoff; unknown age and ADMIN accounts are retained. It runs transactionally
before serving requests. Deleted and renamed-away names are immediately reusable
with fresh account IDs; old sessions cannot authorize the replacement account.
See [account lifecycle](https://github.com/kramano/clipcascade-rs/blob/main/docs/account-lifecycle-policy.md)
for activity semantics and configuration boundaries. Compose users supply these
settings through service `environment` overrides; there are no matching shorthand
variables in the current templates.

The listener serves plain HTTP/WebSocket. HTTPS/wss requires an external TLS
terminator. The repository's `docs/docker-compose.md` provides Compose deployment
and `docs/docker-compose-review.md` records actual container/TLS evidence. Rust has
no PostgreSQL or external-broker runtime profile and no multi-node coordination.
There are no package feature switches for these modes; SQLite session persistence
is selected at runtime. Client AES-GCM/PBKDF2 is separate from authentication:
clients send SHA3-512 credentials, and Rust stores salted Argon2id hashes.

The bootstrap file must be regular, nonempty UTF-8 and at most 4096 bytes.
It contains the exact password, including any newline, and on
Unix must not be accessible to group or others (for example, mode `0600`).
Bootstrap creates an administrator only in an empty database. In-memory sessions
are lost on restart. Persistent sessions retain expiry and revocation across
restarts, using fresh process-local authorization bindings. Clients must reconnect
WebSockets; no socket or WebRTC channel is restored. Clean/SIGKILL process tests
do not establish physical power-loss guarantees. Run one process per database.
Starting in memory mode clears previously
persisted sessions, so enabling persistence again cannot revive them.
Start with a disposable local database and synthetic data.

## License and notices

GNU GPL version 3 only (`GPL-3.0-only`); see [LICENSE](LICENSE).
Copyright (C) 2026 Rust ClipCascade contributors.
The port and changes were developed in November–December 2026, based on the
GPLv3 ClipCascade project. Upstream source reference:
`2f027d88b2a6b4f77d2b100840072df17343d3d8`.

The bundled js-sha3 0.8.0 asset remains MIT-licensed, Copyright 2015–2018
Chen, Yi-Cyuan. Its original header is retained; the full notice is in
[assets/js-sha3.LICENSE](assets/js-sha3.LICENSE). Cargo dependencies retain their
own licenses. Preserve applicable notices and provide Corresponding Source
when distributing GPL-covered binaries.

Repository: [kramano/clipcascade-rs](https://github.com/kramano/clipcascade-rs).
Additional attribution: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
