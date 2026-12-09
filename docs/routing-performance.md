# Per-user routing: validation and release A/B

Measured 2026-12-09. Implementation `3f2ea9aef93be537e4be94ed38f76c53f0bb503d`,
base `685597d271ad70b225326c7e9c4db1f3badc5476`, branch codex/user-routing.
[Index design and remaining shared costs](user-routing.md).
Later [review](user-routing-review.md) fixed pending-SocketOpen cancellation and
hardened internal target IDs. Performance was not rerun after those fixes.

## Implementation validation

| Check | Recorded result |
| --- | --- |
| `cargo test --workspace --locked` | 123 passed: 2 library, 97 binary, 4 extensions, 13 recipients, 7 state |
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | exit 0 |
| Verus `--no-cheating` | 99 verified, 0 errors |
| Negative mutations | 23/23: state 8, extended 13, selector 2; each with runtime witness and intended proof failure |
| Shared HTTP/STOMP/extended contract | 202 passed |
| Harness in the same run | 73 passed, including 6 benchmark-runner checks |
| Separate Rust reference-defect regressions | 10 passed |

No skip/xfail; both disposable network servers stopped cleanly without forced kill.
Runs preceded commit but used final production files; dirty metadata is retained.
[Summary/source hashes](performance-data/2026-12-09-routing/validation/summary.json)
links the actual files, logs and mutation diagnostics. Java was unchanged/not rerun.
Before the final A/B series, revoke cleanup was made immediate on next owner command,
without waiting for writer scheduling, and an unpolled-writer abort regression added.
The interrupted earlier series is excluded; main A/B uses the final measured B.

## Method

Separate clean A/B trees and CARGO_TARGET_DIRs, release locked offline builds, identical
Cargo.lock, no extra RUSTFLAGS/allocator/runtime-thread/serialization/limit changes.
Rust 1.100.0, aarch64-apple-darwin, Mac16,12,24 GiB RAM, 10 logical CPUs, on battery;
frequency/core placement not fixed. Identity/run JSON stores power/thermal/environment.

| Binary | SHA-256 |
| --- | --- |
| A | `fa2da61d639ae8b8da044c458363db462f33a94890e36597e33dda961758e928` |
| B | `622b4ac37a4f351a62ea990ff82c6db653bfc0326c9a94b378f7c693d36765b3` |

routing_scaling.py reuses benchmark.py from 092ebe7 and the same independent client:
health/readiness barrier on every device, system-wide monotonic clock, Mach conversion,
wsaccel 0.6.7. rusage_info_v4 instruction/cycle layout was checked against local SDK.
All synthetic loopback traffic; separate generator, fresh SQLite/private bootstrap,
own-process cleanup, no desktop/clipboard.

Main series:4/64/256 connections, 1/16/64 users, 4 devices/user, one active user/sender,
fanout 3, no-self-echo. Legacy JSON, targeted JSON and CCB1 each carry 256 original
bytes at 100 publications/s, 2s warmup+6s measurement. JSON uses Base64, CCB1 raw bytes.
22s initial idle includes enabled 20s heartbeat and opt-in updates. Three pairs per
level alternate A→B, B→A, A→B, fresh processes, 5s pauses. Separate 4/256pilot uses
2s idle, 1s warmup, 2s measurement and earlier B01706f5; it is not pooled.

Sample server/generator CPU, RSS, physical footprint, instructions/cycles every 0.2s
and at boundaries.100% CPU=one core. Latency spans send to receiver parsing;
scheduled latency also includes generator lateness; percentiles use nearest rank.
JSON oracle checks all envelope values/exact Base64; CCB1 checks entire body bytes.
IDs/recipients/counts/duplicates/foreign deliveries are checked, plus a finite 0.6s
late-observation window.

## Results

Median [min–max] of three runs. CPU is microseconds/delivery, instructions thousands/
delivery, including full relay cost without idle subtraction.

| Connections | Mode | CPU A | CPU B | Instructions A → B | p99 latency A → B, ms |
| ---: | --- | ---: | ---: | ---: | ---: |
| 4 | legacy | 118.5 [118.2–119.6] | 124.2 [121.7–124.9] | 108.8 [106.0–109.0] → 110.3 [110.0–110.7] | 1.97 [1.82–2.20] → 1.97 [1.89–2.01] |
| 4 | targeted_json | 119.8 [118.5–123.9] | 122.3 [120.9–125.7] | 110.7 [109.4–110.9] → 111.8 [111.7–112.7] | 1.89 [1.80–2.58] → 1.97 [1.73–2.74] |
| 4 | ccb1 | 124.8 [124.6–129.2] | 127.9 [124.2–128.6] | 116.7 [116.5–118.1] → 120.1 [118.8–120.4] | 2.12 [2.08–3.60] → 1.99 [1.75–2.21] |
| 64 | legacy | 130.2 [125.4–133.6] | 125.5 [121.2–131.4] | 121.6 [121.6–122.8] → 110.7 [110.2–111.6] | 1.90 [1.83–2.60] → 2.00 [1.98–13.15] |
| 64 | targeted_json | 129.6 [128.9–129.9] | 123.8 [118.9–143.4] | 124.2 [124.1–125.0] → 111.6 [111.1–116.5] | 1.94 [1.91–3.56] → 1.96 [1.95–2.03] |
| 64 | ccb1 | 135.6 [130.5–138.4] | 132.7 [121.9–149.4] | 130.9 [129.2–131.2] → 119.1 [118.3–124.5] | 2.08 [1.90–2.17] → 1.91 [1.84–2.00] |
| 256 | legacy | 161.0 [160.2–164.1] | 124.3 [122.1–125.5] | 211.3 [210.1–211.7] → 109.7 [108.8–110.0] | 2.59 [2.25–3.31] → 2.54 [2.15–2.95] |
| 256 | targeted_json | 166.7 [162.6–168.0] | 125.1 [124.1–127.5] | 218.0 [217.0–218.7] → 113.1 [112.5–113.1] | 2.29 [2.13–2.46] → 2.76 [2.17–3.09] |
| 256 | ccb1 | 161.7 [160.6–171.6] | 129.4 [127.9–130.1] | 219.8 [218.8–222.6] → 117.4 [115.4–118.2] | 3.36 [3.12–3.45] → 2.36 [2.02–2.77] |

Paired B/A ratios at 256 connections:

| Mode | CPU B/A | Instructions B/A |
| --- | ---: | ---: |
| legacy | 0.758 [0.758–0.783] | 0.518 [0.515–0.524] |
| targeted_json | 0.763 [0.745–0.765] | 0.519 [0.514–0.521] |
| ccb1 | 0.791 [0.754–0.810] | 0.531 [0.525–0.537] |

Separately observed idle with all devices subscribed:

| Connections | Idle CPU A/B, % of one core | Control messages A/B |
| ---: | ---: | ---: |
| 4 | 0.008 [0.007–0.008] / 0.008 [0.008–0.008] | 4 [4–4] / 4 [4–4] |
| 64 | 0.067 [0.065–0.069] / 0.070 [0.066–0.071] | 64 [64–64] / 64 [64–64] |
| 256 | 0.354 [0.351–0.362] / 0.251 [0.240–0.265] | 256 [256–256] / 256 [256–256] |

Targeted-JSON resource medians; memory in MiB. Other modes/peaks/cycles/scheduled
latencies remain in JSON/CSV.

| Connections | A/B | Server CPU, % | Server RSS / footprint | Generator CPU, % | Generator RSS / footprint | Send lag p99, ms |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 4 | A | 3.59 | 26.19 / 22.05 | 12.24 | 30.53 / 24.80 | 2.43 |
| 4 | B | 3.67 | 26.17 / 21.97 | 12.02 | 30.45 / 24.67 | 2.41 |
| 64 | A | 3.89 | 28.77 / 24.63 | 12.97 | 32.89 / 27.74 | 2.45 |
| 64 | B | 3.71 | 28.70 / 24.53 | 13.04 | 32.93 / 27.79 | 4.72 |
| 256 | A | 5.00 | 35.83 / 31.72 | 15.54 | 41.55 / 38.27 | 2.45 |
| 256 | B | 3.75 | 35.66 / 31.49 | 15.56 | 41.25 / 37.94 | 4.76 |

Main load phases checked 97,200 deliveries and 42,199,380 STOMP-body bytes, with zero
loss/duplicates/foreign deliveries. All 18 server/generator runs exited cleanly;
1800 deliveries per measured mode. No control MESSAGE fell in measured load phases;
idle/warm counts remain recorded and heartbeats stayed enabled.

At 256 connections paired median CPU fell 24.2% legacy, 23.7% targeted JSON, 20.9% CCB1;
instructions fell 46.9–48.2%. Targeted instructions from 4→256 grew 110.7→218.0thousand
for A versus 111.8→113.1 for B. This supports removal of global routing scans,
not constant total server cost.

At 4 connections B CPU was 2–5% higher: no personal-server benefit was demonstrated.
At 64, B CPU varied more (targeted 118.9–143.4µs) despite lower instructions. Latency
was not uniformly better:256-targeted p99 rose 2.29→2.76ms and one 64-legacy B run
reached 13.15ms. No outlier was excluded. Generator 256-targeted send-lag p99 rose
2.45→4.76ms, preventing attribution of all latency differences to selector code.

RSS/footprint were close (256-targeted A35.83/31.72 versus B35.66/31.49 MiB).
This is not evidence that indexes have negative memory cost: individual allocations
were not isolated. Idle CPU grows with connections in both versions; service traffic
remains counted.

## Interpretation and reproduction

CPU/delivery includes parsing, serialization, queues, admission, writes, runtime and
service traffic, not selector-only time. Raw idle-adjusted values subtract average
idle rate×load duration; bursty 20s maintenance means this is not exact background
separation. Three pairs on one working Mac give descriptive spread, not production
confidence intervals. Frequency/scheduling/background work affect CPU time. Large
payloads, mass revoke, reconnect churn and many active users were not measured.
Source-level complexity/counts are independent evidence from measured timing.

Historical reproduction below intentionally uses the old executable name in those
pinned revisions; the prepared current package is `clipcascade-rs`.

```sh
# Historical revisions: build A and B in separate directories.
git worktree add --detach /tmp/cc-routing-a 685597d271ad70b225326c7e9c4db1f3badc5476
git worktree add --detach /tmp/cc-routing-b 3f2ea9aef93be537e4be94ed38f76c53f0bb503d
CARGO_TARGET_DIR=/tmp/cc-routing-a-target cargo build --manifest-path /tmp/cc-routing-a/Cargo.toml --release --workspace --locked --offline
CARGO_TARGET_DIR=/tmp/cc-routing-b-target cargo build --manifest-path /tmp/cc-routing-b/Cargo.toml --release --workspace --locked --offline
python3 -m venv .venv
.venv/bin/pip install -r requirements-benchmark.txt
.venv/bin/python tools/routing_scaling.py \
  --a /tmp/cc-routing-a-target/release/clipcascade-server \
  --b /tmp/cc-routing-b-target/release/clipcascade-server \
  --a-commit 685597d271ad70b225326c7e9c4db1f3badc5476 \
  --b-commit 3f2ea9aef93be537e4be94ed38f76c53f0bb503d \
  --output reports/my-routing-scaling
.venv/bin/python tools/summarize_routing_scaling.py reports/my-routing-scaling
```

For a pilot add `--levels 4 256 --repeats 1 --idle 2 --warm 1 --seconds 2` with a
new output directory. Collector is macOS-specific; another OS needs an appropriate
collector without changing CPU units or disabling the wire oracle.
[Main identity](performance-data/2026-12-09-routing/scaling/identity.json),
[pilot](performance-data/2026-12-09-routing/pilot/identity.json),
[summary](performance-data/2026-12-09-routing/scaling/summary.json).
Raw files contain synthetic sequence/recipient numbers, hashes/settings/counters,
not passwords/cookies/private databases/clipboard or auth logs. Wire session IDs
were checked only in client memory.
