# P2P wire contract and disposable network checks

The contract was delivered in `65ed91dc4b86874f4196c23a57be3afa2e7b3535` and
is integrated at audited revision `c125bd07c6eea9f64066316ed0cc29680ff4a2ef`.
This is preparation for the stage-5 adapter, not its implementation. Rust still
has no `/p2psignaling` network endpoint. These tests exercise the unchanged Java
release JAR and can exercise an explicitly configured disposable Rust endpoint
once the adapter exists. No Rust core, parser, database or specification is used
as the wire oracle. Signaling does not establish WebRTC data transfer, encryption,
NAT/STUN reachability or revocation of an established client data channel.

## Reference and configuration

Source pin: `2f027d88b2a6b4f77d2b100840072df17343d3d8`. Release v3.5.1 JAR
SHA-256: `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
`reference/java/manifest.json` is mandatory, including for `--jar` overrides.
Source and release binary are independently pinned, not a reproducible-build claim.
The source inspection covered `P2PWebSocketHandler`, `P2PWebSocketConfig`,
`P2PScheduledTasks`, `ClipCascadeProperties`, `SecurityConfiguration`,
`LiveWebSocketService` and the HTTP mode/STUN endpoints. Decisions in
[p2p-core.md](p2p-core.md) remain unchanged.

`tools/run_reference_p2p.py` starts its own loopback JVM with a temporary database,
in-memory sessions, disabled signup/external broker/BFA cache, and these settings:

| Setting | Value / meaning |
| --- | --- |
| `CC_P2P_ENABLED` | `true`; actual process configuration |
| `CC_P2P_STUN_URL` | `stun:contract.invalid:3478`; sentinel, never contacted |
| `CC_ALLOWED_ORIGINS` | `https://p2p.contract.invalid` |
| `CC_MAX_WS_GLOBAL_CONNECTIONS` | `--global-cap`, default `-1` |
| `CC_MAX_WS_CONNECTIONS_PER_USER` | `--user-cap`, default `-1` |
| `CC_P2P_SIGNALING_RATE_LIMIT_PER_SEC` | `--rate`, default `-1` |

Authenticated fixtures require `/server-mode == {"mode":"P2P"}` and
`/stun-url == {"url":"stun:contract.invalid:3478"}` **before** scenarios run.
Origin, quotas and rate assertions then check observable enforcement. Merely
changing a profile label cannot make the suite pass against P2S. `--base-url`
configures no external process: its owner must install the same effective values.
The URL must not contain credentials. Accounts and all HTTP/WebSocket transports
are disposable; never use production or personal accounts.

Connection caps accept `-1` or nonnegative values, rejecting other negatives.
The implemented network matrix is global 0/1/2, per-user 1/2, and combined 2/1;
per-user zero is a separate correctness regression. Rate checks cover -1, 0 and 1
messages/second. Larger rates and floating-point/millisecond threshold equality
are not established by these network observations. Exact arithmetic properties
belong to the already existing core tests/proofs.

## Commands and selection

Use a Python environment containing `requirements-test.txt`; Python with OpenSSL
avoids the macOS system Python LibreSSL/urllib3 warning. This task used an isolated
Python 3.12.16 environment at `target/p2p-venv/`, never another chat's environment.
The dependency files and shared runners were not changed.

From the worktree root:

```sh
PY=.venv/bin/python
JAR=reference/java/artifacts/ClipCascade-Server-v3.5.1.jar

$PY -m pytest tests/harness/test_p2p_runner.py -q
$PY tools/run_reference_p2p.py --jar "$JAR" --suite all
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --global-cap 0
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --global-cap 1
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --global-cap 2
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --user-cap 1
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --user-cap 2
$PY tools/run_reference_p2p.py --jar "$JAR" --suite limits --global-cap 2 --user-cap 1
$PY tools/run_reference_p2p.py --jar "$JAR" --suite rate --rate 1
$PY tools/run_reference_p2p.py --jar "$JAR" --suite rate --rate 0
$PY tools/run_reference_p2p.py --jar "$JAR" --suite rate --rate -1

# These assert correctness and may/must fail on the pinned Java reference.
$PY tools/run_reference_p2p.py --jar "$JAR" --suite regressions --user-cap 0
$PY tools/run_reference_p2p.py --jar "$JAR" --suite races

$PY -m tests.support.p2p_process_audit --jar "$JAR"
$PY tools/run_reference_p2p.py --jar "$JAR" --suite generated \
    --replay tests/p2p/fixtures/lifecycle.json
```

`fixed` is the default; `all` selects fixed + generated/replay + slow. `slow`
can be run alone. `limits`, `rate`, `regressions` and `races` are explicit separate
selections because they need different configurations or test known defects.
`--replay` runs only the selected portable fixture. No skip/xfail conceals a
missing adapter or a reference failure. Existing P2S `--suite all` still does
not collect P2P network tests; its harness selection can include the offline
P2P harness tests safely.

The same suite against a future disposable Rust adapter (server already running,
credentials supplied privately through `CC_TEST_ADMIN_PASSWORD`):

```sh
$PY tools/run_reference_p2p.py --base-url http://127.0.0.1:18081 --suite all
# Restart/configure that disposable server for each corresponding matrix point.
$PY tools/run_reference_p2p.py --base-url http://127.0.0.1:18081 --suite limits --user-cap 2
$PY tools/run_reference_p2p.py --base-url http://127.0.0.1:18081 --suite races
```

Direct pytest use is also possible, with the standalone plugin and conftest cut:

```sh
$PY -m pytest --confcutdir=tests/p2p -p tests.support.p2p_fixtures \
    tests/p2p/test_fixed.py --p2p-url http://127.0.0.1:18081 \
    --p2p-profile p2p-memory-sessions
```

This plugin uses the shared independent HTTP client and account resource scope,
but never the shared P2S admin/profile fixture. Renaming has a small mutable-name
fixture because deleted/renamed Java account names cannot simply be reused.

## Observable contract

| Area | Assertions and boundaries |
| --- | --- |
| Upgrade | Authentication required; allowed origin succeeds, foreign origin gets 403. HTTP redirects are denial, not an upgraded socket. |
| Identity/order | Canonical fresh UUID per connection, including reconnect; `ASSIGNED_ID` precedes `PEER_LIST`. |
| Membership | Full duplicate-free same-user list including self; join, third peer, leave, replacement; UUID list ordering is deliberately not asserted. |
| Routing | OFFER, ANSWER, ICE_CANDIDATE preserve original text including whitespace, Unicode/NUL escapes and opaque nested fields. Self-routing is allowed. |
| Claimed sender | Missing, null, forged and object-shaped `fromPeerId` are preserved. Authenticated socket and target determine eligibility; this field is not authenticated identity. |
| Isolation | Foreign, unknown and stale targets, unknown types: no delivery; later ordered self-probe confirms progress. |
| JSON shape | Missing/null/wrong-shaped fields and top-level null/list/number/string are ignored when they do not identify a supported same-user route. |
| Empty/malformed | Empty text/binary bypass the limiter. Whitespace-only text is ignored by the parser but consumes rate credit. `{`, `{broken` and a literal NUL close with 1011. |
| Binary | UTF-8 binary becomes forwarded TEXT; invalid binary UTF-8 byte `ff` inside a JSON string becomes U+FFFD. This is conversion behavior, not opaque binary relay. |
| Limits | Admission at 0/1/2 boundaries, policy close 1008 on excess, global versus same-user scope, disconnect/revoke slot release, concurrent upper bound and usable settled capacity. |
| Rate | Full first-frame bucket, empty bypass, nonempty unknown/null/object/whitespace/binary consumption, silent drop, refill, independent connections and fresh replacement bucket. Exhausted malformed frames are dropped before parse; after refill they close 1011. |
| Revocation | POST `/logout` revokes one login; DELETE `/logout-session` and admin user logout revoke all target logins; global logout also revokes administrator/foreign users. Password/self/admin changes, disable, enable-again, rename and delete close affected signaling sockets with 1008. |
| Authority | Foreign user admin-logout and missing-CSRF admin logout are denied with no socket revocation or foreign delivery. |
| Pending upgrade | HTTP request paused before its final header delimiter uses a captured cookie; completion after revoke must be denied. This is before authentication, not an instrumented pause inside server auth. |
| Race | Client barrier overlaps upgrade initiation with revoke. Allowed outcomes are HTTP denial or assignment/control frames already admitted before revoke, followed by 1008. A self OFFER sent after the revoke HTTP response must never arrive. |

Mass revocation can enqueue intermediate full membership snapshots before closing
another peer. Tests allow only duplicate-free subsets of the original same-user
room that include the still-live recipient. Rejected Java upgrades may also emit
redundant unchanged lists. These control notifications are not signaling delivery;
other payloads are never silently drained.

Ordinary negative windows are 0.5 seconds, generated scenarios 0.1 seconds after
an ordered positive probe, and rate-drop windows 0.25 seconds. Positive reads
and close waits have five-second bounds. Such observations do not prove eternal
silence. Concurrent admissions have no prescribed winner; pending transport
accounting may reject contenders, but cannot exceed the cap, and settled slots
must remain usable. The race barrier does not control scheduling inside either
server, so a passing attempt does not prove absence of the race.

## Real heartbeat observations

Java fixes ping at 40 seconds and stale-pong at **strictly greater than 120
seconds**, checked at a scheduler tick. There is no invented short-interval
property or production bypass. The test has a 170-second loop deadline, allows
36–44 seconds between observed pings and requires a stale close after 120 and
within 165 seconds (threshold plus scheduler phase and observation tolerance).

The client calls `recv_frame`, not websocket-client's auto-pong `recv_data_frame`.
It explicitly answers one peer's pings and withholds the other peer's pongs.
The silent peer must close 1001, disappear from the survivor's list, and the
responsive peer must still route a self OFFER. Timing and close code are saved
without peer IDs in `heartbeat.json`.

The standalone slow run observed pings at 38.329, 78.328, 118.324 and 158.329
seconds, then close 1001 at 158.332 seconds. The full-suite run had a different
scheduler phase: 13.726, 53.724, 93.722 and 133.726 seconds, close at 133.726.
Neither result claims a connection-relative first ping at exactly 40 seconds.

## Generated scenarios and replay

Six deterministic bounded Hypothesis examples each create fresh accounts/sockets,
including every retry/shrink. The independent state is a symbolic slot map:
0/1 belong to one account, 2/3 to a foreign account. Connect/disconnect update this
map; routing eligibility is live membership and equal symbolic owner. Historical
UUIDs are retained solely to probe stale targets; the oracle imports no Rust core.
A fixed bootstrap exercises same-user and forbidden foreign routing, followed by
up to ten generated actions. The checked-in lifecycle replay also covers leave,
reconnect, stale target, self target and unknown type.

`tests/p2p/fixtures/lifecycle.json` is a small versioned grammar of operation and
integer slot triples. No credentials, cookies, account names, runtime UUIDs or
socket handles occur in the portable file. Every executed scenario is saved by
content hash; `scenario.json` retains the last failing attempt during shrinking.
This is a separate P2P grammar, not an expansion of another task's P2S schema.
`race-*.json` records symbolic action, synchronization boundaries and outcome.
The replay reproduces actions, not OS scheduling or a guaranteed globally minimal
counterexample. These small budgets do not establish exhaustive state coverage.

## Confirmed Java defects and intentional deviations

1. **Per-user cap zero admits the first peer.** Java checks the cap only when the
   room already exists. With global unlimited and per-user zero, a newly logged-in
   account receives ASSIGNED_ID instead of close 1008. The strict regression fails
   on the JAR. Correct behavior admits no peers, matching the existing Rust core.
2. **Global logout can miss an upgrading signaling socket.** On three fresh runs,
   a client initiated authenticated upgrade concurrently with
   `DELETE /admin/logout-all-sessions`. After HTTP 200, it read ASSIGNED_ID, sent
   `{"type":"OFFER","toPeerId":"<assigned>","data":"after-revoke-response"}`
   and received that OFFER. This is delivery of newly sent traffic after revoke,
   not buffered pre-revoke data. Source inspection shows memory-session upgrade
   registration lacks an authoritative post-auth/revoke gate; the decorator's
   post-upgrade validity check is conditional on JDBC sessions. The observed
   global case is a defect; individual passing race attempts establish no wider
   guarantee. `--suite races` keeps strict assertions for all ten mutation kinds.

The shared passing selection excludes these explicitly named correctness sets;
it does not weaken the invariants or hide failures. Do not port either defect.
No Rust production code, Java source/JAR/pin, shared configuration, requirement,
workflow or P2S runner was modified.

## Runner integrity and historical validation (2026-12-09)

The runner records manifest identity, Java/Python/Hypothesis versions, requested
settings, collected node IDs, test exit, process lifecycle and elapsed time.
Startup is bounded at 90 seconds; collection at 30; ordinary suites at 240;
`all` at 600. JUnit must be nonempty, have no failure/error/skip, and match both
the number and identities of independently collected tests before reporting
success. Unknown profiles/suites and mismatched matrix settings fail immediately.
A failed suite returns nonzero and still tears down the owned JVM. External
endpoints are never stopped by the runner. Upgrade exceptions strip response headers so Set-Cookie cannot enter failure logs.
Runtime logs are local evidence with
the bootstrap password redacted, not portable replay artifacts.

SIGTERM/SIGINT unwind cleanup; the subprocess helper terminates and reaps pytest,
then the JVM gets a bounded graceful stop (forced kill is reported as unclean).
The opt-in real-process audit interrupts only after the pytest PID is recorded,
checks both PIDs are gone, the loopback port refuses connection and the temporary
runtime directory has actually disappeared. It also checks a real P2S instance
is rejected, and a separately owned external P2P instance passes while remaining
running until its owner tears it down. Startup/deadline errors and empty,
incomplete, wrong-identity, failed/skipped JUnit are covered by offline harness
negative controls.

Recorded branch results, not rerun by the documentation audit (local reports are ignored artifacts):

| Command/selection | Result | Evidence directory under `reports/` |
| --- | --- | --- |
| `pytest tests/harness/test_p2p_runner.py -q` | 26 passed | terminal result |
| `pytest tests/harness -q` | 170 passed, no warnings | terminal result |
| `--suite all` | 47 passed in 278.37s; total runner 285.661s | `p2p-8ls2khmt` |
| `--suite slow` standalone | 1 passed in 159.55s | `p2p-qnr1xuqa` |
| limits global 0 / 1 | 3 / 3 passed | `p2p-eeppb2t7`, `p2p-jsf7z_y4` |
| limits global 2, final settled-capacity check | 3 passed | `p2p-4jt3204t` |
| limits per-user 1 / 2 | 3 / 3 passed | `p2p-dyku2xw7`, `p2p-qy4zu7c8` |
| limits global 2 + per-user 1 | 3 passed | `p2p-j5qr85u1` |
| rate 1 / 0 / -1 | 2 / 2 / 2 passed | `p2p-g2klphbt`, `p2p-mra4x_5_`, `p2p-nkry85la` |
| zero-user-cap correctness | 1 failed, expected defect; exit 1 | `p2p-p54sc3zg` |
| upgrade/revoke correctness races | 9 passed, global case failed; exit 1 | `p2p-5oqx68_p` |
| final generated + saved scenarios | 2 passed in 25.20s | `p2p-w9jf8jn3` |
| explicit portable replay only | 1 passed in 4.72s | `p2p-a1__45mo` |
| real process audit | SIGTERM cleanup verified; wrong mode exit 1; external P2P 2 passed | `p2p-audit-aeqt8ztm/audit.json` |

All completed owned JVM runs above exited cleanly with 143, without forced kill.
The earliest standalone slow/limit runs used isolated Python 3.9 and emitted the
system LibreSSL warning; the complete all-suite, later matrix, harness and audit
used isolated Python 3.12/OpenSSL without it. Early diagnostic failures exposed
client redirect handling, permissible intermediate snapshots, and whitespace
semantics; they are not counted as contract passes. The final zero-cap and global
race failures remain visible as reference defects.

No Cargo/Verus/mutation commands were needed or run: this change touches no Rust
body, specification or adapter. Existing proof counts and old CI results are not
claimed as fresh validation. No WebRTC data channel was established.

## Integration points and remaining adapter obligations

The dedicated plugin, tests and runner are integrated. The
[workflow](../.github/workflows/check.yml) now has a separate Java durable/P2P job
including capacity/rate points; the [integration review](completed-tasks-review.md)
records later local results. Workflow configuration alone is not a hosted CI pass.
P2P remains separate from P2S `all`. A Rust launcher must supply an actual P2P
process or use external mode with equivalent settings, never relabel P2S.

The adapter must provide authenticated/origin-checked `/p2psignaling`, mode/STUN
HTTP values, fresh peer IDs, ordered assignment/list effects, faithful text and
binary conversion/parsing, the configured quotas/token bucket, heartbeat/pong and
close-code mapping, and bounded writer/backpressure behavior. Authenticate and
register peer generations under the same authority boundary as every revoke;
recheck signaling admission against both endpoint generations and authorization.
Wire revocation into both P2S and P2P owners without resurrecting old login events.
Reject unsupported negative caps. Preserve untrusted `fromPeerId` as payload.

The passing wire tests are one acceptance layer, not a replacement for internal
controlled interleaving tests of auth-to-registration and check-to-write races,
queue/backpressure limits, authorization expiry, or stale callbacks. Pending
handshake accounting, slow writers, large-message/fragmentation ceilings and
cross-process/durable-session P2P behavior remain additional work. The future Rust
adapter must also pass the zero-cap correctness test and the strict race suite;
a Java passing subset alone cannot establish its correctness.
