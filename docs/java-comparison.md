# Rust and Java: differences and corrected defects

This comparison describes Rust `main` at `16dc0b0d31648672b426e0dda45590218bc30422`,
reviewed on 2026-12-10. It is an independent implementation of the client protocol,
not a complete replacement for every Java feature or a compatible database format.
See [compatibility](compatibility.md) for the contract and
[remaining work](remaining-java-port.md) for missing features.

“Java” below means the pinned ClipCascade source
`2f027d88b2a6b4f77d2b100840072df17343d3d8` and the independently pinned **v3.5.1**
release JAR in the [manifest](../reference/java/manifest.json). A reproducible build
linking those artifacts has not been established. These findings do not establish
the behavior of later upstream releases. Linked reports retain the revisions and
conditions of their actual runs; this documentation update did not rerun them.

## Implementation and operational differences

| Area | Pinned Java implementation | Rust implementation and consequence |
| --- | --- | --- |
| Runtime and networking | JVM, Spring Boot/Security/WebSocket and Spring STOMP broker infrastructure | Tokio, Axum/Tower and a synchronous application core. The bounded STOMP codec is application code, following a [library evaluation](stomp-codec-evaluation.md). |
| Accounts and storage | JPA, H2/PostgreSQL options, separate credentials and metadata | SQLx/SQLite, stable account IDs and activity on the account row. No Java database/schema importer. |
| Password storage | BCrypt of the client wire credential | Salted Argon2id of the same SHA3-512 wire credential. No BCrypt import; this changes storage, not the client login protocol. |
| Initial administrator | Shared default password with a change-password warning | Explicit private password file for an empty database; no shared default password. This is an intentional bootstrap policy. |
| HTTP sessions | Spring sessions, optional JDBC persistence | Library memory sessions by default or opt-in SQLite records and durable authorization grants. Cookies and stored Java sessions cannot be migrated directly. Recovery creates fresh core bindings; sockets must reconnect. |
| Routing and revocation | Spring handlers/broker and session lifecycle | Explicit core transitions, effects and a transport-admission gate. Already admitted bytes cannot be recalled. Java also has ordered delivery, outbound bounds and socket revocation; those are not unique Rust features. |
| Slow writers | Java/Tomcat timeout tracks write progress | Rust's whole-message write timeout can close a slow but progressing transfer. This is a behavioral tradeoff, not a demonstrated Java defect. |
| Login policy | Java tracker/cache and callbacks | Bounded histories, explicit trusted proxies and single-use success tickets; saturation denies new histories. Lockout remains process-local, even with durable HTTP sessions. |
| Account activity | Separate metadata, presentation-formatted lock duration | Nullable epoch-second activity on the stable row; unknown IP/time stays unknown, lock duration is stored in seconds. Admin read projections are still missing. |
| Deployment | Java database and optional external STOMP-broker profiles | One process per SQLite database, Compose with an external TLS terminator. No PostgreSQL, external broker or multi-node coordination. Java's broker option alone does not establish a complete application cluster. |
| Verification | Upstream tests and behavior used as reference evidence | Shared Python black-box scenarios, bounded Hypothesis generation/replay, independent runtime models and Verus on actual synchronous production bodies. Parsers, SQL, async adapters and client cryptography remain outside the proofs. |

Detailed design: [architecture](architecture.md), [component boundaries](structure.md),
[sessions](durable-sessions.md), [login policy](http-lockout-integration.md) and
[account lifecycle](account-lifecycle-policy.md). Resource and speed comparisons
belong to the [measured workloads](performance.md); Rust is not claimed to be
universally faster or to have a proved bound on total process RSS.

## Corrected defects reproduced against the reference server

These rows describe failing requirements, not merely different implementation
choices. Tests retain the correct assertion on both servers: a Java failure is
recorded, not converted into a skip, xfail or language-specific expectation.
Some rows group several test cases; this is not a vulnerability count.

| Trigger / requirement | Observed Java behavior | Rust behavior and evidence |
| --- | --- | --- |
| STOMP CONNECT without `accept-version`; unsupported version through CONNECT or STOMP | No response within the recorded 5-second observation | Fall back to 1.0 when absent; reject unsupported negotiation with ERROR/close. [Tests](../tests/regressions/test_stomp_negotiation.py), [review](legacy-websocket-review.md#java-deviations-and-limits). Bounded silence is not a claim of eternal silence. |
| Literal interior CR in STOMP 1.0/1.1 headers; a body on SUBSCRIBE 1.0 | Valid fixtures receive ERROR | Preserve literal legacy header data and ignore the 1.0 SUBSCRIBE body. [Tests](../tests/regressions/test_stomp_legacy.py), [review](legacy-websocket-review.md#java-deviations-and-limits). |
| Split a valid CRLF header terminator between WebSocket messages | Stream decoder rejects the partitioned frame | Parse the same byte stream independently of those message boundaries. [Portable regression](../tests/corpus/regressions/p2s-v1-crlf-split.json), [generated/replay evidence](protocol-properties.md). This establishes the documented cases, not every possible partition. |
| HTTP binary-recipient discovery before clipboard subscription or after unsubscribe | Connected but non-receiving peers remain discoverable | Return receive-ready membership consistent with recipient updates. [Test](../tests/regressions/test_discovery_readiness.py), [review](p2s-review.md). |
| CCB1 header with a second JSON token, trailing garbage or UTF-16 encoding | Permissive JSON decoding accepts the malformed wire envelope | Require exactly one complete UTF-8 JSON object; do not relay malformed frames. [Tests](../tests/regressions/test_ccb1_envelope.py), [review](p2s-review.md). |
| Create or rename an account using edge characters that login trims | Account mutation succeeds, but login cannot address the accepted name | Reject such names without silently renaming them. Valid internal characters and Unicode remain supported. [Registration reproduction](http-auth-review.md#java-bugs-are-not-the-contract), [rename tests](../tests/regressions/test_account_session_controls.py). |
| Rename an absent/wrong-case account; admin logout with wrong-case username | Rename returns 500; logout reports no active sessions while the real account stays logged in | Return explicit 400 invalid-user/not-found responses, without mutating another account. [Cases and evidence](account-session-controls.md#controlled-tests-and-reference-deviations). |
| Logout after WebSocket upgrade but before STOMP CONNECT / P2P admission | A stale connection can survive the upgrade/revocation race | Reject stale admission and close revoked transports. [P2S integration](parallel-integration-review.md), [fresh strict result](evidence/account-policy-p2p-review/revoked-upgrade.json), [P2P race tests](../tests/p2p/test_races.py). The fresh P2S record establishes a data opcode after logout; its payload was not retained. The recorded Java P2P failure is current-login logout, not every revocation operation. |
| P2P sender supplies another `fromPeerId` | Claimed sender is forwarded unchanged | Derive the sender from the authenticated connection. [Strict spoofing tests](../tests/p2p/test_spoofing.py), [adapter results](p2p-network-adapter.md#fresh-results). |
| P2P per-user connection cap is zero and the room is new | First peer bypasses the zero cap | Deny all peer admissions at zero, including first-room creation. [Test](../tests/p2p/test_regressions.py), [adapter results](p2p-network-adapter.md#fresh-results). |
| Untrusted caller changes forwarding headers between login attempts | Caller-controlled IP identity bypasses the tested per-IP lockout | Use the TCP peer unless it is an explicitly trusted proxy; validate its chain. [HTTP regression](../tests/lockout_regressions/test_http_lockout_regressions.py), [policy and observations](http-lockout-integration.md). |
| Concurrent account creation at USER cap one | Recorded probe admits all eight requests | Count and create atomically; failed attempts consume no quota. [Integrity tests](../tests/account_lifecycle_regressions/test_integrity.py), [recorded results](account-lifecycle-policy.md#validation). |
| Recreate a deleted or renamed-away username before restart | Metadata reserves the freed name; creation returns 400 | Free the name after commit; assign a fresh stable ID and reject old cookies/grants before and after restart. [Integrity tests](../tests/account_lifecycle_regressions/test_integrity.py), [selected lifecycle requirement](account-lifecycle-policy.md#intentional-corrections). |

The last row is an intentional account-lifecycle correction: live-name uniqueness
still holds, but the old requirement to reserve a deleted name was replaced by
immediate safe reuse. Reusing a name does not erase its login lockout history.

## Confirmed Java service defects, with a narrower reproduction boundary

The [lockout probe](../tools/lockout-reference/LockoutReferenceProbe.java) calls
real classes extracted from the checksum-verified release JAR. It does not run
HTTP or a database. Its [report](lockout-core.md#reference-evidence-and-deviations)
separates these observations from network compatibility:

| Reproduced service behavior | Rust correction |
| --- | --- |
| Late success cleanup clears a newer IP lock | Require the latest single-use attempt ticket; stale success cannot clear or admit. |
| Positive `Integer.MAX_VALUE` base duration multiplied by two produces an expired deadline | Saturating wide arithmetic; overflow cannot make the lock expire early. |
| Success after tracker deletion throws `NullPointerException` | A missing/recreated tracker rejects the old ticket without accepting the login. |

Rust core proofs and runtime witnesses cover the synchronous policy; separate
controlled HTTP integration tests check callback/admission ordering. This does
not claim that all three Java service interleavings were reproduced over HTTP.

## Additional policies and source-based corrections

These have explicit Rust tests or proofs, but are **not additional black-box Java
bug reproductions**:

- Startup purge retains unknown age and excludes administrators, checks strict
  cutoff ordering and avoids timestamp-plus-timeout overflow. Java source exposes
  nullable-signup dereferencing and unchecked arithmetic; the wire API cannot
  install arbitrary historic metadata for the shared tests. See
  [lifecycle corrections](account-lifecycle-policy.md#intentional-corrections).
- Unknown valid usernames participate in lockout, histories have capacity and
  retention limits, invalid configuration fails, and admission uses bounded
  names and password-hashing concurrency. These are explicit resource/policy
  extensions; every difference from Java is not automatically a Java bug.
- Activity, credentials and version changes use transactional SQLite rows. Rust
  rollback tests do not establish a reproduced partial metadata/credential commit
  in Java, whose controller mutations are also transactional.

## Client cryptography and the known P2P dependency issue

Clipboard encryption remains in the stock clients: PBKDF2 key derivation and
AES-GCM payload encryption. Neither server needs the derived clipboard key.
Renaming a username affects the clients' key derivation. Logout revokes server
access/signaling; it cannot remotely close an already established WebRTC channel.

[Stock Linux P2P E2E](p2p-client-e2e.md) demonstrated bidirectional text, image and
file transfer on a local container bridge, with both Rust and Java controls and
new transfers while the server was suspended. The review records a
[fresh Rust rerun](account-policy-p2p-review.md#fresh-stock-client-p2p-result).

The `aiortc 1.10.0` runtime with `pyOpenSSL 26.5.1 / cryptography 51.0.1` stalled
in DTLS, including in an independent no-server probe. Test-only pins to
`pyOpenSSL 24.3.0 / cryptography 44.0.3` enabled the recorded runs on both servers.
This remains a **known client dependency issue**, not a Rust server fix or a
general recommendation to downgrade dependencies. The exact root cause and all
affected versions/platforms are not established; see the
[reproducer and limits](p2p-client-e2e.md#runtime-failure-and-independent-reproducer).

## What is still missing

Java's optional public signup/CAPTCHA, admin read/list/export/pagination APIs,
full browser administration and ancillary version/help/donation routes are not
yet implemented. Some operator options also remain. PostgreSQL and an external
broker are optional future deployment work, not prerequisites for v1 protocol
compatibility. See the [ordered plan](remaining-java-port.md).

There is no Java database/session migration, multi-node Rust deployment or
physical power-loss guarantee. Local client and Compose results do not establish
physical-host/NAT/TURN/mobile interoperability, public ACME or sustained
production load. The source crate is prepared and the container image can be built locally; neither
the crate nor a GHCR image has been published by this project at the revision above.

## Finding and rerunning the evidence

[Runner/profile documentation](testing-strategy.md#runners-and-profiles) lists
the distinct P2S, P2P, durable-session, lockout and lifecycle commands. No single
`--suite all` includes all of them. The P2S generated suite retains the Java CRLF
failure, and the baseline retains the strict pre-CONNECT revocation check.
Dedicated defect selections are expected to fail on the pinned Java reference;
passing subsets are not full compatibility passes.

Use disposable instances only. Keep source/JAR pins and shared assertions intact.
Local `reports/` files cited by older reviews are ignored execution artifacts;
committed tests, reviews and selected `docs/evidence/` records remain navigable
from a fresh checkout. A historical report is evidence of its recorded run,
not a promise that its local report directory is bundled in this repository.
