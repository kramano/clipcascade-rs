# Routing A/B evidence

- `scaling/identity.json`: final A/B commits, binary/runner/client/Cargo.lock hashes,
  toolchain, Python dependencies, hardware and exact scenario settings.
- `scaling/<repeat>-<connections>-<a|b>/phases.json`: measured and warmup phases,
  CPU time, instructions/cycles, latency, byte/count oracle, RSS/footprint, control counts.
- Corresponding `resources.csv.gz`: raw cumulative resource samples (monotonic
  seconds, CPU seconds, memory bytes, hardware instruction/cycle counters).
- `deliveries.csv.gz`: raw `phase,recipient,seq,due,sent,arrived,body_bytes`.
  Recipient 0 is the sender; only 1/2/3 may appear. Time is system-wide monotonic
  seconds. Payload is deterministic `benchmark.Payload`; received JSON values/base64
  and complete CCB1 bytes were checked in memory before recording each row.
- `run.json`: generator exit, clean server shutdown, environment before/after.
- `summary.json` / `phases.csv`: reproducible aggregation; median/min/max and
  per-repeat B/A ratios, keeping each measurement visible.
- `pilot/`: short preliminary 4/256 pilot, deliberately separate. Its B is
  `01706f5`, before the final lifecycle cleanup fixes; see its own identity.
- `validation/summary.json`: final source hashes and fresh test/proof results.
  The three `*-mutations.json` retain witnesses, commands, exact obligations,
  hashes and exit codes. Log names in those original summaries map to
  `<state|extended|selector>-<log-name>.gz` here. Other logs are gzip-compressed
  under their descriptive names. Core proof sources did not change during the
  final adapter-only lifecycle fixes.
- `sha256.json`: hashes of every stored evidence file except the manifest itself.

The interrupted preliminary main series was discarded from the comparison.
No credentials, cookies, runtime databases, private worker specs or clipboard
content are stored here. All accounts/payloads were synthetic and loopback-only.
CSV compression is lossless; use `gzip -dc <file.csv.gz>` to inspect.
