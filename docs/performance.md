# Local Java/Rust ClipCascade comparison

Measured 2026-12-08 on one machine. These are two specific P2S implementations with
in-memory sessions, not an isolated language effect. Neither server was tuned during
the experiment; no desktop/clipboard was used. Subsequent routing changes have their
own [A/B report](routing-performance.md).

## Results

In this profile, warm no-client RSS medians were 91.7 MiB Rust versus 513.7 MiB Java.
Across six fixed loads, median Rust RSS was 4.5–5.8x lower and CPU 1.9–5.9x lower.
This compares whole implementations against Java defaults, not languages in isolation.
All 495,078 deliveries (247,539 per implementation) were verified with zero losses,
duplicates, wrong recipients, byte/envelope errors or unexpected disconnects.
All six processes stopped normally: Rust 0/JVM SIGTERM 143, no forced kill.

Values are median [min–max] of three repeats, not confidence intervals. R/J is a ratio
of medians; 100% CPU means one core.

| Metric | Java | Rust | Rust/Java |
|---|---:|---:|---:|
| Until /health, s | 3.060 [2.805–3.295] | 0.036 [0.028–0.037] | 0.012 |
| Until first authenticated delivery, s | 4.257 [3.976–4.623] | 0.169 [0.136–0.183] | 0.040 |
| RSS without clients, MiB | 513.7 [446.6–526.6] | 91.7 [91.1–97.9] | 0.178 |
| RSS with 4 clients, MiB | 516.1 [446.6–530.3] | 91.7 [91.3–98.0] | 0.178 |
| RSS with 32 clients, MiB | 590.6 [560.9–648.7] | 104.0 [97.6–108.7] | 0.176 |
| CPU without clients, % of one core | 0.389 [0.332–0.797] | 0.001 [0.001–0.002] | 0.002 |
| CPU with 4 clients, % of one core | 0.575 [0.449–0.696] | 0.007 [0.006–0.008] | 0.013 |
| CPU with 32 clients, % of one core | 0.260 [0.249–0.321] | 0.028 [0.024–0.029] | 0.109 |

Idle CPU is below 1% of one core for both; huge ratios near zero do not imply similarly
large savings in billable CPU capacity.

| Workload | CPU Java, % | CPU Rust, % | R/J CPU | RSS Java, MiB | RSS Rust, MiB | R/J RSS |
|---|---:|---:|---:|---:|---:|---:|
| JSON text | 26.91 [25.82–28.78] | 5.78 [4.92–6.05] | 0.215 | 526.7 [458.1–535.5] | 91.7 [64.3–98.0] | 0.174 |
| JSON image | 17.62 [16.97–21.93] | 4.44 [3.59–4.67] | 0.252 | 537.4 [467.1–544.4] | 92.2 [67.4–98.1] | 0.172 |
| JSON files | 32.63 [32.40–35.76] | 5.57 [5.04–6.05] | 0.171 | 464.9 [384.4–544.4] | 100.3 [100.0–104.3] | 0.216 |
| CCB1 text | 13.87 [13.72–15.18] | 5.59 [5.50–5.66] | 0.403 | 466.4 [405.3–544.5] | 104.3 [100.5–105.6] | 0.224 |
| CCB1 image | 7.99 [7.62–8.21] | 4.15 [3.77–4.53] | 0.520 | 458.8 [412.6–549.0] | 101.2 [87.3–105.5] | 0.220 |
| CCB1 files | 14.12 [13.40–15.32] | 6.50 [6.19–6.85] | 0.461 | 463.5 [432.3–549.0] | 102.3 [95.4–107.1] | 0.221 |

[Full tables](performance-data/2026-12-08/tables.md) include CPU seconds, sampled peak
RSS, physical footprint, bytes/s, generator resources and latency ranges.

### Latency and throughput

Milliseconds; median of each run's respective percentile:

| Workload | Java p50 / p95 / p99 | Rust p50 / p95 / p99 | R/J p99 |
|---|---:|---:|---:|
| JSON text | 0.692 / 1.672 / 2.099 | 0.724 / 1.248 / 1.589 | 0.757 |
| JSON image | 4.316 / 6.453 / 7.343 | 3.333 / 5.113 / 5.783 | 0.788 |
| JSON files | 31.265 / 39.969 / 55.075 | 17.551 / 24.594 / 25.978 | 0.472 |
| CCB1 text | 0.822 / 1.520 / 1.869 | 0.693 / 1.199 / 1.495 | 0.800 |
| CCB1 image | 2.790 / 4.107 / 4.652 | 1.873 / 2.778 / 3.293 | 0.708 |
| CCB1 files | 14.417 / 18.144 / 19.698 | 8.778 / 11.304 / 12.965 | 0.658 |

Both sustained offered rates: approximately 600/120/36 deliveries/s for text/image/files.
Files delivered 31.64 MiB/s original bytes in both; JSON bodies 42.18 MiB/s versus CCB1
31.64 MiB/s. Fixed offered work means lower CPU is not higher measured throughput.

With 32 connections/fanout 3, all 200/800/2000publish/s steps completed. At the highest,
Java 5997.7 and Rust 5997.6 deliveries/s used 19.25%/13.16% CPU (R/J0.683). This is an
achieved lower bound, not saturation. Generator used 49.5%/53.0% core with send-lag
p99 0.111/0.134ms.

Rust was not uniformly faster: small-JSON p50 0.724 versus 0.692ms (4.6% higher,
overlapping ranges). At 2000publish/s Rust p99 0.463[0.316–0.556] versus Java
0.340[0.316–0.345]ms, R/J1.362; the winner reversed in repeat 2. At 800, p99 was close
and Rust p95 slightly worse. Image/file advantages are clearer than a general
claim of better tail latency.

### Stability and memory

Fixed-phase CPU changed within runs: Java CCB1-text first/second halves were
16.92→13.64%,14.89→12.92%,14.92→12.64%.36s warmup does not prove steady-state JIT;
JIT/GC/scheduling/background causes were not profiled. [Half-phase data](performance-data/2026-12-08/stability.csv)
records all phases. Ratios apply to this procedure, not indefinitely warm JVM operation.

After 30s without clients, median RSS was Java 812.7[718.6–865.5]MiB versus Rust
104.2[43.7–108.9]MiB; both dropped markedly in repeat 3. Physical footprint remained
roughly steady: post-load Java 806.4[801.5–816.5], Rust 24.5[24.5–26.6]MiB; pre-load
idle Java 412.7[405.2–441.4], Rust 22.6[22.5–23.9]. Footprint is not interchangeable
with RSS, and falling RSS does not prove heap reclamation.

This was a busy working Mac: post-run vm_stat showed about 7.5 GiB of compressor pages;
continuous memory pressure was not traced. RSS/latency can reflect background work.
Available pmset snapshots had no thermal/performance warnings; temperature was not
measured. No settings or unrelated processes were changed.

### Retained evidence

[Identity](performance-data/2026-12-08/identity.json),1-java through 3-rust each contain
run.json (environment/readiness/shutdown), phases.json, 5Hz resources.csv.gz and every
delivery in deliveries.csv.gz. [Aggregate](performance-data/2026-12-08/aggregate.csv)
has absolute median/min/max; full tables add ratios. [Excluded pilots](performance-data/2026-12-08/excluded-pilots.json)
remain separate. summarize_benchmark.py verified six runs, settings, exact ID/recipient
sets/counts and raw-derived percentiles, including compressed-CSV revalidation.
[SHA256SUMS](performance-data/2026-12-08/SHA256SUMS) covers recorded artifacts.

## Artifacts and environment

Rust server tree 2758601ea63e9425c4992636c632bccf6d2f2d8c from main
685597d271ad70b225326c7e9c4db1f3badc5476; runner b93bdab (initial 86cbb9b).
Desktop branch was absent and server/manifests/lockfile unchanged. Release locked
offline build, default profile, no RUSTFLAGS/LTO/target-cpu/allocator tuning;
Rust 1.100.0, aarch64-apple-darwin, LLVM 23.1.5. Binary SHA-256
fa2da61d639ae8b8da044c458363db462f33a94890e36597e33dda961758e928.

Java v3.5.1 from [manifest](../reference/java/manifest.json), SHA-256
9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5; source independently
pinned without reproducible-build proof. Homebrew OpenJDK 25.0.2 ARM64, java -jar
with loopback bind and no explicit heap/GC/JIT flags; JAVA_TOOL_OPTIONS,
JDK_JAVA_OPTIONS,_JAVA_OPTIONS cleared. Ergonomic G1 heap initial 384 MiB/max 6144 MiB
is configuration, not measured RSS.

Mac16,12 AppleM4, macOS 15.3,24 GiB, 10 physical/logical CPUs (4 performance+6 efficiency),
AC power; repeat 2 Java read-only check showed lowpowermode 0. Background apps stayed
running; load/power/warnings were recorded. Separate Python 3.9.6 generator used
requests 2.32.5, websocket-client 1.8.0, wsaccel 0.6.7 (accelerated validation/masking,
not disabled checks), identical for both. LibreSSL/urllib3 warning remains; plain
HTTP/WS loopback, no TLS.

## Equivalent workload and different defaults

Both use loopback, P2S, built-in relay, in-memory sessions, signup/P2P/external broker
off, 1 MiB declared/2 MiB transport limits. Fresh DB/bootstrap admin plus one synthetic
normal user per process. All WebSockets share that user's HTTP session; two server-side
logins remain. idle_0 has no keepalive HTTP or WS clients.

Rust uses SQLite/SQLx, Argon2, Tokio/Axum; Java file H2/AES, Hibernate/Spring/Tomcat, BCrypt.
Auth/setup CPU appears in startup/first delivery, not relay phases. Storage engines
were not equated. Normal Java INFO stdout/rolling logs and Rust startup/shutdown
stderr remain; no payload-debug logs. Counts are retained, temporary logs deleted.
This is default implementations, not identical logging/storage backends.

CONNECT 1.2, binary=ccb1, updates, no-self-echo, heartbeat 20000,20000. All clients subscribe;
each must observe the final recipient set and drain setup snapshots. Generator reads
controls, handles WS control frames through library and sends 20s STOMP heartbeat.
CPU includes service traffic; 22s idle captures normal refresh. Rust's4 MiB/64messages
per connection plus user/process budgets and Java's native buffer policy were not
made identical; these loads avoid overflow and do not compare slow-reader behavior.

## Workload and order

Three fresh-process pairs:Java→Rust, Rust→Java, Java→Rust, 15s between processes.
OS filesystem caches were not cleared; initial hashing reads binaries.36s equal
warmup (six codec/size combinations×6s) does not establish complete JIT warmup.

| Type | Opaque bytes per publish | Publish/s | Duration | Deliveries per repeat |
|---|---:|---:|---:|---:|
| text | 256 | 200 | 12 s | 7200 |
| image | 65 536 | 40 | 12 s | 1440 |
| files | 921 600 (900 KiB, 87.9% of common limit) | 12 | 30 s | 1080 |

One sender, three targets, four connections; table first JSON then CCB1. Identical
payload/metadata across pairs except random connection IDs. JSON Base64 encodes the
same bytes CCB1 carries with encrypted:true; synthetic opaque ciphertext, no actual
crypto/compression. JSON checks parsed content, CCB1 entire byte body; phase/sequence
metadata and exact recipients detect loss/duplicates/errors.

Then 32subscribed clients, 22s idle and CCB1-text steps 200/800/2000publish/s×6s, fanout 3;
other 28receivers and sender get no clipboard. Stop growth on errors or send-lag
p99>100ms; lag>2s aborts phase. This is not a saturation search. idle_4 precedes
fixed load and idle_32 follows it, so their RSS difference is not bytes/connection.
Three 10s recovery windows follow disconnect, without forced GC; 30s retention is
not proof of leak (allocators, size classes, history, caches also matter).

## Measurement definitions

Readiness is Popen→health 200/exactOK, 20ms polling/200ms request timeout. First delivery
also includes worker startup, admin login, user creation/login, two connects/subscriptions
and actual 256-byte JSON delivery, not bind-only timing. System clock_gettime monotonic
has a common process origin; Python 3.9 time.monotonic origins differed in pilot and
were corrected before the series.

CPU uses whole-PID user+system proc_pid_rusage with mach_timebase_info conversion,
separately for generator; CPU seconds/wall seconds×100. RSS ri_resident_size is
sampled 5Hz plus boundaries; sampled peaks may miss short events. Raw includes footprint,
absolute counters and timestamps. Latency spans before send through full STOMP frame
receipt before payload validation; framing/network/relay/client parsing/GIL contribute.
Open-loop scheduled latency adds generator lateness with bounded backlog. Deliveries/s
includes drain; original/body bytes exclude STOMP/WS/TCP/control overhead. Nearest-rank
file p99 has 1080 deliveries but 360independent publications per repeat (correlated fanout),
so this is descriptive, not an SLA/rare-pause estimate.

## Measurement-tool corrections

Excluded pilots found an invalid extra JSON encrypted field, a pure-Python UTF-8
validator bottleneck (~one generator core and slow-reader disconnects), inconsistent
clock origins and idle_32 setup-update draining. Corrections removed the extra field,
added wsaccel without disabling validation, used common clocks and per-client final
membership barriers. These were methodology/generator fixes, not server changes.
Harness independently checks CPU against getrusage, cross-process clocks, corrupt/
wrong-phase content, duplicate/wrong recipients and nearest-rank outliers.73 harness
tests passed before measurements; unchanged server contract/Verus were not rerun.

## Reproduction

On macOS with Java in PATH. Commands use the current prepared binary name; reproducing
the exact historical measurement requires the pinned old source and its original
`clipcascade-server` binary, rather than treating today's HEAD as the measured build.

```sh
python3 -m venv .venv
.venv/bin/pip install -r requirements-benchmark.txt
.venv/bin/python tools/fetch_reference.py
cargo build --release --workspace --locked --offline
.venv/bin/python -m pytest tests/harness -q
.venv/bin/python tools/benchmark.py \
  --jar reference/java/artifacts/ClipCascade-Server-v3.5.1.jar \
  --binary target/release/clipcascade-rs \
  --output reports/my-pilot --pilot --repeats 1
.venv/bin/python tools/benchmark.py \
  --jar reference/java/artifacts/ClipCascade-Server-v3.5.1.jar \
  --binary target/release/clipcascade-rs \
  --output reports/my-comparison --repeats 3
.venv/bin/python tools/summarize_benchmark.py reports/my-comparison
```

Offline builds require cached dependencies; first use a locked online build if needed.
Adjust binary path for CARGO_TARGET_DIR. Runner records binary hash but does not build
it; output directory must be new. finally stops own processes; forced kill is failure.
Only own temporary credentials/DB/logs are removed. Reports hold synthetic IDs/counters/
versions, no cookies/passwords/plaintext/clipboard/payload dumps.

WAN/TLS/proxy, many users/logins, reconnect storms, durable sessions, external broker,
auth throughput, long soak, mobile, deployment/cost and tuned Java/Rust were not measured.
Container limits alter JVM ergonomics; shared/compressed memory complicates accounting.
Lower RSS alone does not establish billable infrastructure savings.
