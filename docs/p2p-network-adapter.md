# P2P network adapter

Implemented from `c125bd07c6eea9f64066316ed0cc29680ff4a2ef` on
`codex/p2p-network-adapter`, in an isolated checkout. This is a signaling adapter,
not a server WebRTC implementation. The verified `server/src/p2p.rs` bodies,
Java reference, source/JAR pins, dependency manifests and lockfile are unchanged.

## Configuration and HTTP surface

P2S remains the default. Set `CLIPCASCADE_P2P_ENABLED=true` to select P2P.
Authenticated `/server-mode` returns `{"mode":"P2P"}` and `/stun-url` returns the
configured URL. `/p2psignaling` is available in P2P mode; `/clipsocket` is available
in P2S mode. An authenticated upgrade to the inactive mode returns 404. The
existing HTTP login, CSRF, account mutation and session storage policies apply.

| Environment variable | Default | Meaning |
| --- | --- | --- |
| `CLIPCASCADE_P2P_ENABLED` | `false` | Select P2P instead of P2S |
| `CLIPCASCADE_P2P_STUN_URL` | `stun:stun.l.google.com:19302` | Advertised URL; server never contacts STUN |
| `CLIPCASCADE_MAX_WS_GLOBAL_CONNECTIONS` | `-1` | Unlimited or a nonnegative admitted-peer cap |
| `CLIPCASCADE_MAX_WS_CONNECTIONS_PER_USER` | `-1` | Unlimited or a nonnegative same-account cap |
| `CLIPCASCADE_P2P_SIGNALING_RATE_LIMIT_PER_SEC` | `-1` | Nonpositive disables; positive integer up to `u32::MAX` enables the core bucket |
| `CLIPCASCADE_ALLOWED_ORIGINS` | `*` | Existing comma-separated exact origins or wildcard; origin-less native clients allowed |
| `CLIPCASCADE_SESSION_PERSISTENCE_ENABLED` | `false` | Existing opt-in SQLite session store, also usable in P2P |
| `CLIPCASCADE_SESSION_TTL_SECONDS` | `31557600` | Existing HTTP inactivity expiry; socket traffic does not renew it |
| `CLIPCASCADE_MAX_MESSAGE_SIZE_MIB` | `1` | Existing frame/message bound: twice this value, capped at 16 MiB |

Caps below -1 and positive rates exceeding `u32` fail configuration. Zero caps
admit no peers. A cap refusal upgrades and closes with 1008, as the reference
wire contract expects. Pending upgrades already hold their admitted peer slot;
failed/cancelled upgrades release it through the same RAII lease as open sockets.

## Authority and lifecycle

`auth::Registry` owns a P2P network alongside its P2S network. P2P registration,
nonempty input processing and transport authorization go through the existing
bounded auth mailbox. Registration rechecks the current login after HTTP
middleware authentication. Every existing login/account revocation path and
shutdown dispatches to both networks. Logout of one login preserves other logins;
account/global operations, password, status, rename and deletion revoke the
appropriate sockets before the successful HTTP response.

The P2P core receives stable account IDs and fresh process-local login events.
Restored durable credentials are revalidated by the existing session owner and
receive a fresh binding. P2P callbacks also carry a random process namespace:
a key from an old process cannot authorize a replacement process's socket even
if numeric connection/generation values coincide.

Transitions and `Sink::start_send` share a short synchronous mutex. The writer
first awaits readiness, asks the auth owner to expire sessions and check both
endpoint generations, then consumes a revision/expiry ticket under that mutex.
An intervening mutation forces a fresh check. The ticket deadline is the earlier
of sender and recipient HTTP-session expiry. No gate spans readiness, flush,
SQLite or any other await. Already admitted bytes cannot be recalled.

The core emits assignment before full same-user peer lists, including self.
Connections use UUIDv4 bits with the existing cryptographic session ID generator;
UUID history and generations remain core-owned and never reused. Join, leave,
reconnect and same-user OFFER/ANSWER/ICE_CANDIDATE selection use the actual core.
Target lookup requires the exact canonical UUID text, as Java's string lookup
does. Unknown types, foreign/unknown/stale targets and unsupported JSON shapes
produce no signaling delivery.

A socket's lease retires its exact generation on cancellation, failed upgrade,
reader/writer error, timeout and normal disconnect. Even a successful auth-owner
open reply dropped before its caller resumes owns this lease. Reader and writer
are sibling futures inside the upgrade task, not detached spawned tasks. Closing
one cancels the other; queue permits are dropped, and survivor lists are emitted.

## Wire identity correction

This task explicitly changes the older sender-preservation decision in
`p2p-core.md` and `p2p-wire-contract.md`. Those shared documents belong to the
parallel documentation task and were not edited here.

The authenticated connection is the authority for `fromPeerId`. Missing, null,
forged and object-shaped sender fields become that connection's assigned UUID.
Other JSON values are preserved. If `fromPeerId` already equals the canonical
sender, the original text is forwarded byte-for-byte, including whitespace.
Correction reserializes the JSON object, so whitespace and object-key order can
change. Every queued body is immutable and has its own monotone payload ID.
The synchronous core's opaque-payload contract is unchanged; the adapter supplies
the corrected body and never trusts client sender identity.

The former 12 sender-preservation cases are now **strict correctness assertions**
in `tests/p2p/test_spoofing.py`; they are not skipped or xfailed. The shared fixed,
generated/replay and rate scenarios use canonical sender fields and still run
identically against both implementations. Thus the shared passing suite retains
opaque canonical message checks, while Java's spoofing defect remains observable
in a separately selected failing suite.

## Parsing, rate and liveness

Text is JSON; binary is decoded as lossy UTF-8 and forwarded as text. Empty text
and empty binary bypass bucket initialization/consumption. Every other data
message consumes before parsing, including whitespace, unknown types and invalid
JSON. The bucket starts full on the first charged message and uses the existing
integer-millitoken core with monotonic milliseconds. Exhaustion silently drops;
malformed JSON after successful consumption closes 1011. Whitespace-only JSON
input is ignored after charging, matching the reference's no-tree result.

Each connection schedules pings every 40 seconds. Pong receipt updates its age;
a scheduler tick with integer-millisecond age strictly greater than 120 seconds queues the final
ping and a 1001 close. The final ping is flushed before closing, matching the
observed reference path. The first Rust tick is connection-relative; Java uses a
process scheduler phase. The shared test constrains cadence and aging, not the
phase of the first ping. No shortened production timer or test bypass is added.

## Bounds and backpressure

The adapter reuses `delivery::Budget` and its existing semaphore reservation
infrastructure. Limits apply to queued and currently flushing frames:

| Scope | Messages | Bytes |
| --- | ---: | ---: |
| Connection | 64 | 4 MiB |
| Account | 256 | 16 MiB |
| P2P network in this process | 4096 | 64 MiB |

Control and signaling share a FIFO queue. Exhaustion retires the recipient with
1008 and publishes survivor lists. Close/revoke uses a separate watch signal,
so a full queue cannot block cleanup. Writes and close attempts each have a
10-second deadline; broken or stalled transports are then dropped. Account
budgets remain shared while old queued/in-flight permits exist, including across
reconnect. Shutdown seals admissions and signals all sockets.

These are queue budgets, not a total RSS guarantee. Axum buffers, pending request
bodies, core histories and temporary full-room snapshots are additional memory.
The core retains tombstones and scans history; this change makes no throughput,
compaction or overall bounded-memory claim. Configure caps for the deployment.
Revocation cannot close an already established client-to-client WebRTC channel.

## Validation commands

Use an environment containing `requirements-test.txt`. The Rust launcher reuses
`run_reference_p2p.py` collection, profile checks, test selection, JUnit identity
validation, bounded subprocess handling and cleanup. It builds the actual binary
and records its hash, source commit, dirty state and effective configuration.
Unknown/unimplemented profiles fail at argument parsing. The ordinary wire runner
supports `p2p-memory-sessions`; restart coverage uses the explicit session runner
mode below, rather than relabeling a memory process as durable.

```sh
python tools/run_rust_p2p.py --suite all
python tools/run_reference_p2p.py --suite all --jar /path/to/pinned.jar
python tools/run_rust_p2p.py --suite generated --replay tests/p2p/fixtures/lifecycle.json
# The same --suite/--global-cap/--user-cap/--rate arguments work on both launchers.
python tools/run_rust_p2p.py --suite limits --global-cap 2 --user-cap 1
python tools/run_rust_p2p.py --suite rate --rate 1
python tools/run_rust_p2p.py --suite regressions --user-cap 0
python tools/run_rust_p2p.py --suite spoofing
python tools/run_rust_p2p.py --suite races
python tools/run_sessions.py --server rust --mode p2p
python tools/run_sessions.py --server java --mode p2p --jar /path/to/pinned.jar
python -m tests.support.p2p_process_audit --server rust
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m pytest tests/harness -q
python tools/run_rust.py --suite all
python tools/run_sessions.py --server rust
python tools/check_http_lifecycle.py
```

The CI job `rust-p2p` runs wire/generated/real heartbeat, strict races/spoofing/
zero-cap correctness, all six cap combinations, all three rate profiles and P2P
durable restart checks plus the process-lifetime audit. The Java job also runs
the same P2P durable checks; existing P2S jobs remain separate.
No core or proof was modified; Verus and negative mutations were therefore not
rerun for this adapter-only change. Cargo still runs the existing core properties.

## Fresh results

Validation date: 2026-12-09. Local disposable instances only. Reports are ignored
runtime artifacts under `reports/`; they include JUnit, selected node IDs,
process termination, sanitized replay inputs and heartbeat timestamps. Python
3.9 emitted its environment's urllib3/LibreSSL warning; tests used plain HTTP
on loopback. This is not TLS validation.

| Check | Fresh result | Local evidence under `reports/` |
| --- | --- | --- |
| Rust complete fixed/generated/heartbeat | 40 passed | `p2p-rwkr4dm4/` |
| Java fixed, including client Ping/Pong and Close | 37 passed | `p2p-nickhmzc/` |
| Java generated/replay | 2 passed in the earlier full shared run; explicit replay 1 passed | `p2p-kvkl0ytc/`, `p2p-pobahnum/` |
| Final Java real heartbeat | 1 passed | `p2p-23jai5ii/` |
| Rust/Java caps: global 0/1/2, user 1/2, combined 2/1 | 3 passed at each of 6 points, each implementation | `p2p-*/run.json` with `suite=limits` |
| Rust/Java rates -1/0/1 | 2 passed at each point, each implementation | `p2p-*/run.json` with `suite=rate` |
| Rust zero-user cap | 1 passed | `p2p-7404e448/` |
| Rust canonical sender | 12 passed | `p2p-s1yd8hz1/` |
| Rust upgrade/revoke races | 10 passed | `p2p-awavpz_c/` |
| Java strict correctness suites | zero-user cap: 1 failed; spoofing: 12 failed; races: current logout failed, 9 passed | `p2p-xh50_7ma/`, `p2p-nwwvv31k/`, `p2p-cti42rfr/` |
| Rust/Java P2P durable restart/revoke | 10 passed each | `sessions-rust-in7365vq/`, `sessions-java-kddbgkfk/` |
| Existing Rust memory/durable session suite | 25 passed | `sessions-rust-k813koz7/` |
| Existing P2S all (299 contract + then-current 178 harness cases) | 477 passed | `rust-all-_zxpokvz/` |
| Existing P2S correctness regressions | 18 passed | `rust-regressions-s9u4qsei/` |
| Rust process audit | SIGTERM reaps server and pytest, port released, runtime removed; wrong mode fails; external process preserved | `p2p-audit-fcftk69_/audit.json` |
| Cargo workspace | 178 passed, none failed/ignored | `cargo-release-candidate.log` |
| Strict Clippy; fmt | both passed | `clippy-release-candidate.log`, `fmt-release-candidate.log` |
| Offline harness; focused P2P harness | 184 passed; 32 passed | `harness-final.log`, `p2p-harness-verified.log` |
| Existing HTTP lifecycle | 6 passed | `http-lifecycle.log` |

Final real heartbeat observations: Rust close 1001 at 160.001s;
Java close 1001 at 158.226s. Both retained a responsive peer
that could subsequently route an OFFER. These are scheduler observations,
not a throughput or real WebRTC result.

The final P2S collection contains 483 cases: the same 299 contract cases plus
184 harness cases. All six newly added harness cases passed in the separate
final harness run; the long-running P2S process had collected its 477 cases
before those additions. No contract case was omitted or skipped.

A repeated heartbeat run also exposed an invalid cross-socket observation order
in the original test: the survivor's PEER_LIST could be read before the other
socket's already-sent final ping/close. The shared test now accepts either read
order, while still requiring >120 seconds, exactly the survivor membership,
three or more pings per socket, the 40-second cadence and close 1001 by 165 seconds.
An initial pong followed by an ordered self-probe anchors last-pong age before
the silent interval; this avoids subtracting join latency from a strict threshold.
The initial failure remains in `reports/p2p-pu__upm3`; it is not counted as a pass.

The first Rust race run received correct Close 1008 but the independent client's
reply encountered BrokenPipe and discarded that observation. The client now
retains the already-read close code if its close reply fails; two offline tests
cover this. The final strict race run passes without weakening the required code
or permitting any post-response signaling.

## Required follow-up edits to shared documentation

The separate documentation task should update these existing files:

- `README.md` and `server/README.md`: selectable P2P configuration and runner links.
- `docs/p2p-core.md`: adapter is implemented; replace the old untrusted sender
  preservation policy with the canonical identity correction described here.
- `docs/p2p-wire-contract.md`: current shared/correctness split, Rust launcher,
  durable coverage, queue limits and fresh evidence; keep historical Java evidence.
- `docs/remaining-java-port.md` stage 5 and progress table: adapter, heartbeat,
  limits and revocation are implemented; actual client WebRTC remains pending.
- `docs/compatibility.md`, `docs/testing-strategy.md`, `docs/durable-sessions.md`
  and architecture/structure maps: add the network adapter and P2P restart tests.

Signaling-only checks do **not** establish real WebRTC clipboard transfer,
client encryption, TURN support, NAT/STUN reachability, mobile/desktop client
interoperability, production load or multi-process deployment. The next separate
client test must actually establish a data channel and transfer encrypted data.
