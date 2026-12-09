# Generated P2S contract and portable replay

This suite exercises the existing `p2s-memory-sessions` profile through HTTP and
WebSockets. It neither imports server code nor reads a database, and has no
implementation-language branches. Source reference:
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; the release JAR remains separately
checksum-pinned by `reference/java/manifest.json`.

## Scope and independent oracle

Nine wire properties cover legacy JSON, targeted JSON and CCB1 in each of STOMP
1.0, 1.1 and 1.2. Three lifecycle properties generate permutations of
unsubscribe/resubscribe, disconnect/reconnect and current-login logout/fresh
login, with publications between transitions. Every history starts with two
users, three explicit scenario HTTP logins and four subscribed connections, including a same-user
nonbinary recipient and a foreign-user binary recipient. Logout also closes the
second connection sharing that login. Surviving logins continue publishing.

Generated inputs include empty/Unicode/NUL text, empty/NUL/non-UTF-8 binary data,
content sizes and receive limits at 0, small inclusive boundaries and 2^53-1,
echo policy, duplicate/unknown/foreign/stale targets, multiple frames per write
and arbitrary byte partitions. LF works in all versions; CRLF is generated only
for 1.2. The suite does not claim coverage of all malformed wire inputs, escaped
header grammars, maximum transport allocations, all account operations, P2P or
concurrent races. Existing baseline and separate correctness regressions retain
those respective responsibilities.

The recipient oracle uses set operations on symbolic scenario state: ready
connections intersect same-user ownership, explicit targets, binary capability
and inclusive receive limits, with the documented JSON echo exemption and CCB1
sender exclusion. It does not call production selectors. JSON expectations are
semantic envelope equality, since the server may serialize JSON differently.
CCB1 expectations are exact original envelope and opaque payload bytes.

SEND framing is built independently of the existing client's encoder. Positive
responses are checked against the original inputs, not an encoder/decoder round
trip. Harness tests also contain literal CCB1/STOMP/UTF-8 vectors and a handwritten
recipient-policy table. The checked-in corpus guarantees combined Unicode, NUL,
opaque bytes, duplicate/foreign/nonbinary targets and inclusive-limit coverage
even if a small generated budget does not draw every category.

## Synchronization and isolation

`ordered-probes-v1` is a mandatory part of the corpus contract:

- Subscription waits for a recipient snapshot adding the symbolic connection;
  newly observed IDs are bound only in memory. It does not use HTTP discovery of
  unsubscribed connections, a documented Java defect.
- Unsubscribe is followed by SEND on that connection and observed probe delivery
  to a ready same-user witness. No elapsed sleep establishes readiness.
- Disconnect waits for its STOMP receipt and closes the transport. Replacement
  subscription waits for the corresponding current membership snapshot.
- Logout waits for the HTTP response, closure of all sockets on that login and
  denial of `whoami`; another login remains available.
- A publication sends all recorded chunks, verifies ordered expected messages,
  then sends an ordered legacy probe with no size metadata. Witness delivery
  confirms processing even when generated targets are all filtered. Every active
  connection then gets a **0.5-second** negative clipboard observation, including
  expected receivers (to detect duplicates). This cannot prove perpetual silence.

Every call to `execute`, including Hypothesis retries, shrinking and final
rechecks, enters its own `account_scope` and socket `ExitStack`. Accounts,
passwords, cookies and connections are fresh. Sockets close before account
cleanup, which attempts every account deletion even after a failure. There is no
function-scoped account fixture reused across Hypothesis examples. The session
administrator is only the provisioning authority. The shared account fixture
also creates one initial HTTP client per account; replay opens no WebSockets
from these provisioning clients and cleans them with the account. Tests cover setup failure,
action failure, deletion failure, fresh identities on retries and an actual
Hypothesis shrink to a portable minimal failing input.

## Version 1 corpus

A corpus is a UTF-8 JSON object with exactly these top-level fields:

| Field | Meaning |
| --- | --- |
| `format_version` | Integer 1 |
| `profile` | `p2s-memory-sessions` |
| `stomp_version` | `1.0`, `1.1` or `1.2` |
| `synchronization` | `ordered-probes-v1` |
| `users` | Unique symbolic users, provisioned afresh on replay |
| `actions` | Ordered login/connect/subscribe/unsubscribe/disconnect/logout/publish operations |

Login handles belong to symbolic users. Connection handles belong to logins;
capabilities, echo and finite/null limits are explicit. Handles cannot be reused;
reconnections use new handles so stale targets can still reference old IDs.
Targets name connection handles or reserved `unknown`, never real peer IDs.
Binary bytes use canonical Base64. Each publication contains 1–4 message inputs
(text, Base64 bytes, declared content size and type), kind, targets, `crlf`, and
`chunks`: successive positive byte lengths, followed by the remaining stream in
one write. Empty `chunks` coalesces the entire stream. Chunk lengths are replayed
after fresh IDs have been substituted; they are not a promise of identical TCP
packetization or identical header offsets across server-generated ID lengths.

Unknown fields, duplicate JSON keys, invalid Base64/Unicode, unsupported profiles
or versions, illegal transitions, unresolved targets and inputs over bounded
budgets fail validation before network access. Limits: four users, 64 actions,
four messages per publication, 32 partition lengths, 256 text characters and
8192 Base64 characters per message; corpus text is capped at 256 KiB.
This is a small protocol grammar, not a general network scripting language.

On failure, `--protocol-failures DIR` writes one `NAME.json` per property and a
`NAME.trace.json` sidecar with completed symbolic observations and failed step.
Each failing shrink candidate replaces the previous file atomically; Hypothesis's final failure recheck saves its reported candidate.
Shrinking may stop early (including Hypothesis's own slow-progress limit), and an
interrupted/timed-out shrink retains the last failing candidate. Neither is a
claim of global or strategy-local minimality. The harness separately demonstrates
a completed shrink to a known minimum. Failure text, credentials, digests, cookies, generated
account names and live peer IDs are not serialized. Copy only the scenario JSON
into `tests/corpus/` after reviewing and classifying a failure. Hypothesis's
private database is disabled; portable replay does not depend on it or a seed.

Successful attempts append case name, canonical scenario SHA-256 and normalized
recipient observations to `DIR/completed.jsonl`. These let independent Java/Rust
runs verify that they exercised identical scenarios and compare their results.
Runner reports beside them retain server identity, profile, budget, pytest
status and shutdown status. The suite contains no skip/xfail compatibility escape.

## Commands and budgets

Install in an isolated environment using `requirements-test.txt`. Hypothesis
**6.141.1** is pinned because it supports the repository's existing Python 3.9
runtime; the other direct dependency pins are unchanged. Newer Hypothesis
versions requiring a newer Python are not necessary for this slice.

```sh
.venv/bin/python -m pytest tests/harness
.venv/bin/python tools/run_rust.py --suite properties
.venv/bin/python tools/run_reference.py --suite properties --jar /absolute/path/to/pinned.jar
.venv/bin/python tools/run_rust.py --replay tests/corpus/p2s-v1-boundaries.json
.venv/bin/python tools/run_reference.py --replay tests/corpus/p2s-v1-boundaries.json --jar /absolute/path/to/pinned.jar
.venv/bin/python tools/run_rust.py --suite all
```

Both runners accept `--property-budget local|ci`; default local runs four
examples per property (48 successful examples across 12 cases), CI runs twelve
(144). Generation is deterministic with the pinned Hypothesis version and test
code, so the same budget produces the same corpus inputs on both servers.
Per-operation transport deadlines are finite; CPU-oriented Hypothesis deadlines
are disabled. Shrinking may need more attempts than `max_examples`. Runners bound
properties/all to 1800 seconds baseline to 600 seconds and other suites to 300 seconds, fail on timeout,
and stop the disposable process. This is a bounded sample, not exhaustive proof.

`--suite properties` selects only generated tests; `--suite replay` selects all
checked-in corpus files; `--replay FILE` selects exactly one and is mutually
exclusive with `--suite`/`--http-only`. `all` includes generated tests, corpus,
existing contract and harness. `baseline` explicitly selects the pre-existing
contract plus harness, excluding properties/replay; it is not a claim that the
new generated contract passed. Existing `http`, `legacy`, `extended` and
`regressions` selections retain their markers. Direct pytest also accepts
repeatable `--protocol-corpus FILE`. Missing/malformed/empty corpus collections
fail; pytest's silent empty-parameter skip is not used.

Runners reject zero/failed/error/skipped reports, including xfail, and require
exactly 12 cases for the generated suite or the selected corpus cardinality for
replay. They remove inherited `PYTEST_ADDOPTS`; selected smaller suites and
budgets are recorded explicitly. Independently review `completed.jsonl` when
comparing the actual generated attempts, rather than treating 12 pytest cases
as 12 network scenarios.

## Difference classification

A failure is evidence to investigate, not an automatic instruction to change
Rust. Classify it as a test bug, Rust incompatibility, confirmed Java defect or
unspecified behavior, using the contract and independent invariants. Confirmed
Java defects belong in `tests/regressions/`, run separately and without xfail;
they must not be hidden in a successful Java compatibility run. No known defect
was reclassified as compatibility merely to make this suite pass.

API references: [Hypothesis settings](https://hypothesis.readthedocs.io/en/latest/reference/api.html),
[reproducing failures](https://hypothesis.readthedocs.io/en/latest/tutorial/replaying-failures.html).

## Confirmed reference defect: split CRLF header terminator

The generated Java run found a valid STOMP 1.2 stream rejected when the blank
header terminator is split between CR and LF across WebSocket messages. A manually
reduced portable witness is
`tests/corpus/regressions/p2s-v1-crlf-split.json`: one user, one explicit scenario login/connection, one
empty JSON publication, byte partition `[85]`. The identical unsplit header is
valid; this boundary is a stream partition, not a literal CR header value.
[STOMP 1.2 framing](https://stomp.github.io/stomp-specification-1.2.html#STOMP_Frames)
permits CRLF and assumes an underlying byte stream. Java's runtime log identifies
Spring Messaging 6.2.9 `StompDecoder.tryConsumeEndOfLine:361`, called from
`readHeaders:229`, with `StompConversionException: '\r' must be followed by '\n'`.
The pinned artifact sends ERROR/close; Rust delivers the expected message.
The final failing candidate retained by Hypothesis is also committed as
`tests/corpus/regressions/p2s-v1-generated-crlf-split.json`; its larger setup and
partition list reflect the generator's shrinking domain. The one-connection
witness above is a further manual reduction.

Classification: **confirmed Java defect**, not an incompatibility to port.
`tests/regressions/test_protocol_partition_replay.py` preserves the correct
expectation separately. The main generator still draws unrestricted valid CRLF
partitions: its Java run is reported as a failure, never xfail or a successful
compatibility result. The ordinary checked-in replay corpus remains separate
from this regression subdirectory. `--replay` can explicitly execute either.

The generated Java run emitted Hypothesis's five-minute slow-shrinking warning;
the retained generated corpus is its final reported candidate, not an established
minimum. Replaying that candidate independently still fails Java and passes Rust.
The one-connection manual reduction avoids waiting for shrinking on future runs.

## Validation on 2026-12-09

Worktree: `/private/tmp/clipcascade-protocol-properties`, branch
`codex/protocol-properties`, implementation commit `92b7fe3`, based on `e539ee1`.
No server/core/manifests or Java reference files changed. Java source pin was
verified directly; both runners verified/configured their disposable servers.
These are fresh runs, not counts copied from earlier reports.

All commands below used this worktree's `.venv/bin/python`. Java commands used
`--jar /Users/max/projects/rust-clip-cascade/reference/java/artifacts/ClipCascade-Server-v3.5.1.jar`.
No shared Python environment was modified. All completed real server runs
recorded clean shutdown without forced kill.

| Command after `.venv/bin/python` | Result | Local report |
| --- | --- | --- |
| `-m pytest tests/harness -q` | 131 passed | Terminal; includes actual failure/shrink and cleanup tests |
| `tools/run_rust.py --suite baseline` | 335 passed (204 contract + 131 harness), 13 explicitly deselected; 236.05 s | `reports/rust-baseline-dxgcqdck/rust.xml` |
| `tools/run_reference.py --suite baseline --jar …` | 335 passed (204 contract + 131 harness), 13 explicitly deselected; 264.27 s | `reports/java-wn1kkoot/java.xml` |
| `tools/run_rust.py --suite properties` | 12 passed, 48 successful generated scenarios; 323.94 s | `reports/rust-properties-miud4mv_/rust.xml` |
| `tools/run_reference.py --suite properties --jar …` | 11 passed, 1 failed; 617.26 s; confirmed CRLF reference defect | `reports/java-lucg4ktw/java.xml` |
| `tools/run_rust.py --replay tests/corpus/p2s-v1-boundaries.json` | 1 passed; 11.24 s, committed implementation | `reports/rust-replay-d9abs7gr/rust.xml` |
| `tools/run_reference.py --replay tests/corpus/p2s-v1-boundaries.json --jar …` | 1 passed; 10.11 s | `reports/java-bh_ys5tv/java.xml` |
| `tools/run_rust.py --replay tests/corpus/regressions/p2s-v1-crlf-split.json` | 1 passed; 6.23 s | `reports/rust-replay-prlnzfyw/rust.xml` |
| `tools/run_reference.py --replay tests/corpus/regressions/p2s-v1-crlf-split.json --jar …` | 1 failed; expected message replaced by Java ERROR; 5.25 s | `reports/java-c6najq8l/java.xml` |
| `tools/run_rust.py --replay tests/corpus/regressions/p2s-v1-generated-crlf-split.json` | 1 passed; 9.10 s | `reports/rust-replay-s1yj880i/rust.xml` |
| `tools/run_reference.py --replay tests/corpus/regressions/p2s-v1-generated-crlf-split.json --jar …` | 1 failed; Java closes publisher before ordered probe reaches witness; 9.48 s | `reports/java-qpskq4p7/java.xml` |

`cargo clippy --workspace --all-targets --locked -- -D warnings`,
`cargo fmt --all -- --check` and `git diff --check` passed. Python runs emitted
the existing Python 3.9/LibreSSL `urllib3` warning; these disposable tests use
loopback HTTP. No dependencies were downgraded or checks suppressed to hide it.

The Java generated run retained 85 distinct successful attempts including
shrinking probes; Rust retained 48. Their intersection contains 46 identical
scenario hashes with **zero normalized observation differences**. Failing and
additional shrinking attempts mean the full attempt sets are not identical.
The five-minute slow-shrinking warning and failing Java exit status remain
visible; this is not a successful generated Java compatibility claim.

The first baseline attempts (`rust-baseline-x5aywre3`, `java-z80wc8dn`) each had
204 passing network contract cases, but 70 harness import failures because runner
helpers were edited while those long-lived pytest processes still held the old
module in memory. Those aggregate runs are not reported as passes. Baseline was
restarted from committed Python code without further code edits; both fresh
aggregate runs passed all 335 selected cases with zero skipped/failed/error cases.

The CI budget of twelve examples per property was not run. Neither `--suite all`
nor the entire pre-existing correctness-regression suite was rerun in this task;
the explicit baseline, generated suite, ordinary replay and two new regression
replays are reported separately.

## Integration notes

Potential overlap with the parallel account/P2P branches is limited to
`tests/support/fixtures.py` (extracting `account_scope`, new pytest options/hooks),
`pytest.ini` markers, `requirements-test.txt`, and `tools/run_reference.py`,
`tools/run_rust.py`, `tools/runner_support.py` selections/report checks. Preserve
the shared no-skip verifier, per-attempt resource scope and explicit profile.
New support/contract/corpus/harness/regression files have task-specific names.
No `test_account_session_controls.py` or future endpoints are required.

This separate document supersedes only the external-Hypothesis/corpus
"not implemented" descriptions in the planning-era `docs/testing-strategy.md`;
central planning/coverage documents were left for coordinated integration.
Retain the confirmed Java-defect distinction when integrating those descriptions.
