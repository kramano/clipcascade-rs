# clipcascade-rs

A Rust implementation of the ClipCascade P2S server, with a synchronous routing
core whose executable bodies are also checked by Verus. This is an independent
port of [ClipCascade](https://github.com/Sathvik-Rao/ClipCascade) by Sathvik Rao
Poladi, not an official upstream release.

Implemented: HTTP login/CSRF, SQLite users, memory or opt-in SQLite sessions, WebSocket/STOMP,
legacy and targeted JSON, CCB1 binary relay, capabilities and recipient updates.
Account controls include rename, enable/disable and explicit user/global logout.
An independent P2P core is available in the library, without a network adapter.
The lockout core is not yet integrated with HTTP login.
P2P server support and production readiness are not claimed. Verus checks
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

This description is audited against repository revision
`c125bd07c6eea9f64066316ed0cc29680ff4a2ef` (2026-12-09).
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

The listener serves plain HTTP/WebSocket. HTTPS/wss requires an external TLS
terminator; a tested reverse-proxy deployment is still separate work. Rust has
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
