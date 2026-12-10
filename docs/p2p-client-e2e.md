# Stock Linux clients: real P2P clipboard smoke

2026-12-10. **Two unchanged official Linux release-package clients established a
WebRTC data channel through the Rust server and transferred encrypted text,
images and files in both directions.** The same smoke passed against the pinned
Java JAR. This is stock package ↔ stock package, using the application's supported
Linux CLI and real, separate X11 clipboards. It is not two macOS executables,
two physical machines, a synthetic peer result, or a GUI tray automation result.
The historical [P2S desktop experiment](desktop-e2e.md) is unchanged.
The [combined independent review](account-policy-p2p-review.md) records runner
corrections and a fresh integrated Rust run; observations below retain their original identities.

## Identity and isolation

- Base: clean `d7c8b7b99428a7e5ec6daf71036feaa1ce6d4425`, branch
  `codex/p2p-client-e2e`, separate local clone
  `/private/tmp/clipcascade-p2p-client-e2e`. The original checkout and its `.git`
  were not changed. A worktree attempt could not write the original `.git`;
  the isolated clone supplied the requested branch without that write.
- Rust: fresh `cargo build --workspace --locked`, debug executable SHA-256
  `a10b85edd4dd3a69b543dd71f6fc871af51986235b4e569dff1c1b81d6c3519c`.
  No Rust source, production configuration, account-lifecycle implementation,
  Java reference or client code was edited.
- Official [v3.5.1 Linux archive](https://github.com/Sathvik-Rao/ClipCascade/releases/download/v3.5.1/ClipCascade_Linux.tar.xz):
  81,860 bytes, SHA-256
  `6d2a01646e29c48cf97a5a58d2cc9ab22b26009dad8bd8ede7920ee249ebfd92`,
  checked against the release API digest. Linux is distributed as Python source,
  not a standalone ELF binary. `main.py` SHA-256 is
  `e0eaf5d765bafe6fbdb37d3f444fbc9e4e563a223e9557d20324c2bc60823e60`.
  The client UI reports **3.5.0** and packaging metadata reports **3.2.0**;
  those labels are retained instead of silently equating them with the asset tag.
- All **49 Python/requirements/packaging files** inside each running container
  were compared with the verified official archive. The release's application,
  cipher, transport, clipboard and login code stayed byte-identical. Python
  executable SHA, every checked file SHA, image ID and full dependency versions
  are in [Rust run identity](evidence/p2p-client-e2e/rust/run.json).
- Reference source pin is `2f027d88b2a6b4f77d2b100840072df17343d3d8`;
  Java release JAR SHA-256 is
  `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
  The JAR was verified by the existing manifest helper. No source↔binary
  reproducible-build equivalence is claimed for Java or other OS clients.
- Host: macOS arm64; Docker Desktop's Linux arm64 VM, two container network
  namespaces, two independent Xvfb servers, two independent profiles/filesystems.
  The virtual bridge is the local network tested. Docker Engine 29.1.3;
  [host/compiler/runtime identities](evidence/p2p-client-e2e/identity.json).

Only the task's containers see their synthetic clipboard fixtures. Neither macOS
clipboard contents nor normal application profiles were read, saved or replaced.
The host server binds a random **loopback-only** TCP port. Clients reach it via
Docker Desktop's `host.docker.internal`; no host ports are published by the
containers. One disposable `p2p_e2e` account has separate ordinary client logins.
The CLI is driven through stdin, including its own SHA3-512 login and KDF path.
No saved authentication/key is injected to bypass login. Fresh-login checks clear
only credentials in the task's private profile while the app is stopped.

Encryption is enabled on both clients, PBKDF2-HMAC-SHA256 with **664,937** iterations,
empty extra salt, and AES-256-GCM. The helper reads back only these non-secret
settings, username and P2P mode. OS keyring and raw-password saving are disabled.
The official X11 implementation falls back to its own xclip polling when GTK `gi`
is unavailable; this is observable in logs and is not a replacement clipboard.
The configured STUN URL is `stun:127.0.0.1:9`; successful candidates are **host**
candidates, without an external STUN/TURN server.

## What was actually observed

Final evidence: [Rust events](evidence/p2p-client-e2e/rust/events.json),
[Java events](evidence/p2p-client-e2e/java/events.json).

| Check | Rust | Java control |
| --- | --- | --- |
| Separate clipboards before client startup | Different exact synthetic values | Same check passed |
| Ordinary authenticated P2P login, matching crypto settings | Passed on both stock clients | Passed |
| Two peer IDs, OFFER/ANSWER, DTLS/SCTP, open channel | Captured + client open-channel count | Same evidence |
| Unicode text A→B and B→A | Exact 67 UTF-8 bytes each | Exact bytes each |
| New text while **all server threads are SIGSTOPped** | Exact 84 bytes in both directions | Same check passed |
| Distinct 17×13 images A→B and B→A | Every decoded RGBA pixel matched | Same check passed |
| 286-byte files A→B and B→A | Stock Download File action; exact filename/bytes/hash | Same check passed |
| Quit/restart B and ordinary fresh login | New peer ID, exact text both ways | Passed |
| Restart server with memory sessions | Old client sessions denied; signaling retry | Same check |
| Explicit client restart/fresh login after server restart | New IDs, exact text both ways | Passed |

Text fixtures include `Привет 👋`, `segunda línea ñ`, direction and a fresh random
marker. Every recovered value is compared byte-for-byte, not only by hash.
The full exact markers and SHA-256 values are retained in the event files.
Images use different background colors in the two directions, with one contrasting
pixel. PNG encodings may differ; decoded dimensions and RGBA bytes are compared.
Files are `bytes(range(256)) + b'CC-P2P synthetic file\x00\xff\n' + direction`.
They are copied as `text/uri-list` and received through the stock Download File
menu, without directly calling application download or decrypt methods.

Image RGBA SHA-256 values:

- A→B: `52ad151f63c40f79c30d31aebc3093efadcb931fe79bff012e01a52dd90661d8`.
- B→A: `e003bf993fc183bea612278090ba5aa3938ddda071f04aad69d01622957e7309`.

File SHA-256 values:

- A→B: `079e729ab4bcdfec268768d0c31bff3514ac701864d08fc4b1d90dfe665d5159`.
- B→A: `9489bcc449d313197f427aa119ba8822b47e1e92d4794c34fb261b400d1b2cd2`.

## Why this proves more than signaling

The sanitized captures contain assigned UUIDs and actual OFFER/ANSWER transport
lines: `m=application … DTLS/SCTP 5000`, host candidate IP/ports and DTLS roles.
The [Rust A signaling trace](evidence/p2p-client-e2e/rust/client-a-signaling.json)
and [B trace](evidence/p2p-client-e2e/rust/client-b-signaling.json) retain original
peer IDs, including the fresh IDs after reconnect/restart. No ICE credentials,
HTTP cookies or SDP authentication material are retained.

The unchanged stock implementation creates `cliptext`, and its `Peers: 1` count
is computed from data channels whose **readyState is open**. That observation is
combined with actual clipboard delivery, not used as the only evidence.
The [DTLS packet metadata](evidence/p2p-client-e2e/rust/client-a-dtls.tsv) records
direct container IP/UDP-port pairs and DTLS record types. The corresponding
[HTTP paths](evidence/p2p-client-e2e/rust/client-a-http-paths.tsv) show authentication,
mode/STUN discovery and `/p2psignaling`, without a `/clipsocket` relay connection.

Most decisively, after channel establishment the helper sends SIGSTOP to the
owned server, creates **new** clipboard markers and obtains exact recipient
bytes in both directions before SIGCONT. The stopped process cannot handle or
relay those new payloads. This is a path check, not a throughput benchmark.

The recipient is the complete stock application. In the verified release files,
`P2PManager._receive` checks the encryption setting, calls
`binary.decode_content`/`CipherManager.decrypt_bytes`, and only then writes the
clipboard. The cipher calls PyCryptodome `decrypt_and_verify`, so a bad GCM tag
cannot reach that clipboard write through this path. Matching crypto settings,
unchanged code and exact receiver clipboard content establish authenticated
client decryption. No independent peer's cipher result substitutes for the
stock receiver. Ciphertext/keys were not exported from the application.

## Restart and authority boundary

After a server restart, both original client cookies returned **302** from
`/whoami` without redirect-following. At the bounded 12-second observation both
clients still reported an open peer with **Signaling: Reconnecting…**. [Rust client logs](evidence/p2p-client-e2e/rust/client-a-log.txt) and
[Java client logs](evidence/p2p-client-e2e/java/client-a-log.txt) show retries using
the expired HTTP session. Explicit client restart and normal fresh
login restored signaling and bidirectional text, with fresh UUIDs.

This does not establish automatic reauthentication, nor does a still-open peer
channel imply unauthorized server signaling. The server controls authentication
and signaling; it cannot recall already transferred bytes or by itself promise
to close an already established direct WebRTC channel. Logout/password-revoke
were not added to this smoke. Existing signaling revocation tests and the older
P2S logout result must not be reinterpreted as P2P data-channel revocation tests.

## Runtime failure and independent reproducer

The release's unconstrained transitive TLS dependencies resolved to
`pyOpenSSL 26.5.1 / cryptography 51.0.1`. With `aiortc 1.10.0`, both stock clients
completed ICE but never opened the data channel in the 45-second window.
An independent two-PC [runtime probe](../tools/p2p_client_e2e/rtc_probe.py), with
**no signaling server**, reproduced the DTLS timeout in 10 seconds. Selecting
`aioice 0.10.2` alone did not fix it. Selecting
`pyOpenSSL 24.3.0 / cryptography 44.0.3` opened DTLS and the data channel; those
versions satisfy aiortc's declared dependency constraints. The same unchanged
stock release package then passed the full Rust and Java smoke.

This locates the observed failure outside the Rust signaling path. It identifies
a working dependency pair, not the exact responsible upstream change or a general
claim that all newer TLS versions fail. No library/cipher/transport monkeypatch
was added. The helper Dockerfile pins the working TLS pair and records all other
resolved versions. Package installation includes `pip check`.
[Diagnostic evidence](evidence/p2p-client-e2e/runtime/) includes the independent
probe's expected exit 1 on the failing image and exit 0 on the working image.
Those probes are not counted as stock client E2E successes.

An earlier Python 3.9 environment failed before login on the official package's
`str | bytes | dict` annotation. Python 3.12 runs it unchanged. Another early
helper attempt read the previous text clipboard before the image arrived; the
helper now waits for a PNG signature before decoding/comparing pixels. No product
bug is inferred from that helper timing error. Failed attempts are summarized in
[attempts](evidence/p2p-client-e2e/attempts.json).

## Reproduction

Prerequisites: macOS Docker Desktop (or an adapted Linux host gateway), Cargo,
the repository's existing Python test environment, and network access for official
release/runtime downloads. No desktop credentials or personal clipboard access
are needed. Use a fresh output directory for every run.

```sh
# From the isolated checkout. Download only the pinned official release asset.
mkdir -p /private/tmp/cc-p2p-build /private/tmp/cc-p2p-docker-config
curl -fL https://github.com/Sathvik-Rao/ClipCascade/releases/download/v3.5.1/ClipCascade_Linux.tar.xz \
  -o /private/tmp/cc-p2p-linux.tar.xz
python3 -c "import hashlib; from pathlib import Path; assert hashlib.sha256(Path('/private/tmp/cc-p2p-linux.tar.xz').read_bytes()).hexdigest() == '6d2a01646e29c48cf97a5a58d2cc9ab22b26009dad8bd8ede7920ee249ebfd92'"
tar -xJf /private/tmp/cc-p2p-linux.tar.xz -C /private/tmp/cc-p2p-build
cp tools/p2p_client_e2e/Dockerfile /private/tmp/cc-p2p-build/Dockerfile

docker --config /private/tmp/cc-p2p-docker-config \
  -H unix:///Users/max/.docker/run/docker.sock build \
  -t clipcascade-p2p-e2e:local /private/tmp/cc-p2p-build
cargo build --workspace --locked
.venv/bin/python tools/p2p_client_e2e/run.py \
  --archive /private/tmp/cc-p2p-linux.tar.xz \
  --docker-config /private/tmp/cc-p2p-docker-config \
  --output reports/stock-rust-new

# Same actual clients and scenario, pinned disposable Java control.
.venv/bin/python tools/p2p_client_e2e/run.py --server java \
  --jar /absolute/path/ClipCascade-Server-v3.5.1.jar --java /absolute/path/java \
  --archive /private/tmp/cc-p2p-linux.tar.xz \
  --docker-config /private/tmp/cc-p2p-docker-config \
  --output reports/stock-java-new

# Independent runtime diagnostic only; exit 0 requires a real open data channel.
docker --config /private/tmp/cc-p2p-docker-config \
  -H unix:///Users/max/.docker/run/docker.sock run --rm -i \
  clipcascade-p2p-e2e:local python - < tools/p2p_client_e2e/rtc_probe.py
```

Change the Docker socket with `--docker-host` when appropriate. The exact image ID,
base image digest and [working dependency freeze](evidence/p2p-client-e2e/runtime/compatible-freeze.txt)
are retained; rebuilding later can otherwise resolve different transitive packages
or OS packages. This is not a claim of bit-reproducible interpreter/image builds.
The host helper used the existing Python 3.9/LibreSSL environment and emitted its
known urllib3 warning; both actual clients used container Python 3.12/OpenSSL.

The runner has bounded observations, owns the server/container/network processes,
and cleans them in `finally`. Raw packet captures contain ephemeral authentication
material and exist only in disposable containers; only allowlisted signaling and
packet metadata are exported. Never publish a raw capture or a client DATA file.
The reports retain full local console output; committed evidence includes distinct
console excerpts, full safe client logs, exact fixture checks and packet metadata.

## Validation and limits

The final stock Rust and Java runs passed, including evidence assertions for
OFFER/ANSWER, DTLS traffic, five distinct assigned IDs and absence of `/clipsocket`.
The runtime reproducer's positive and negative images returned 0 and 1 respectively.
Tooling was exercised by these real runs; no full server/Verus matrix was rerun.
Rust build, Python syntax, evidence consistency/secrets audit and `git diff --check`
were checked. Production Rust/account-lifecycle code is unchanged.

Both final server processes stopped cleanly without forced kill, both task ports
closed, four test containers and their networks were removed, and private runtime
DB/credentials/profiles/captures were deleted. Docker images and verified public
release assets may be retained for reproduction; they contain no test login data.
The pre-existing unrelated Docker container was left running. No merge, push or
release occurred.

Not tested: macOS/Windows binary ↔ binary, physical-host LAN, GUI tray behavior,
Android, external NAT/STUN, TURN, TLS/public deployment, throughput/load, durable
server sessions, or revocation of a ready direct data channel. The smallest next
expansion is the same two-way encrypted-text smoke on two physical machines using
pinned official binaries, with separate system clipboards. It is an expansion of
this bounded Linux release-package result, not a claim of complete E2E readiness.
