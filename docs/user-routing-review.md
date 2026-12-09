# Review of codex/user-routing

2026-12-09. Rechecked 685597d..19dcbb2 against the client contract and actual
Core→Network→owner→writer paths; prior passing reports were not treated as proof.
Fixes were made on codex/user-routing; this review report preceded merge/push.

## Findings and fixes

**P2: canceled SocketOpen reply retained connection capacity.** Owner could send
OpenedSocket successfully, then caller canceled before SocketHandle/Lease creation.
reply.send error handling missed this order. Receiver dropped without an exact-ID
notification. Old per-command global reap removed it; new reap_pending left it until
the periodic sweep.64 canceled replies exhausted user capacity and rejected the
next legitimate upgrade. A regression failed at reviewed HEAD.

OpenedSocket now owns OpenReservation; Drop adds its ID to pending-close. Synchronous
Socket creation disarms it and transfers ownership to Lease. No new timer/global
scan/relaxed cap. Real-owner regression uses FIFO reply barrier and paused Tokio
time: cancel replies, then open successfully without advancing time. With no later
commands the periodic fallback remains; pending reservation has no Core key yet.

**Cleanup test gap.** test_socket_absent formerly checked admission rejection, which
also occurs for registered-but-closed sockets. A test-only owner command now checks
absence from both sockets and by_connection. Writer-abort/unpolled tests use it.
Another regression delays duplicate old-ID notifications until after replacement;
they must not delete replacement/foreign sockets or invalidate a fresh ticket.
Command ordering, not random sleeps, controls the race.

**Internal resolver hardening.** u64::parse accepted +2/+02 as 2 despite exact-wire-ID
requirements. This predated indexes. A direct Network witness reproduced it;
leading plus is now rejected alongside leading zero. External requested_recipients
already forbade plus, so no network authorization bypass was found. Shared JSON/CCB1
regression rejects an entire list containing such alias even with valid ID. The
internal witness is not a reproduced network attack.

## Index and admission correctness

by_user is bidirectionally equivalent to open-slot ownership, with nonempty unique
buckets; lifecycle/stale keys preserve it. subscribed equals active exact-generation
subscription existence; an old true bit after disconnect cannot override live=false,
and reconnect clears it. by_connection is owner-serialized and rechecks full key;
new sockets receive fresh Core slots and SocketIds never repeat. Expiry BTreeSet
tracks admit/touch/revoke and current_account expiry without duplicate renewals;
WS does not touch TTL. Fresh independent sequences/counts at 4–1024 connections passed.

One owner mutates Core/indexes; eligibility changes and Ticket::start share revision
gate. Tickets also check captured sender/recipient/listed-peer deadlines. Close
notifications only schedule exact-ID cleanup, never grant rights. Tests cover unpolled
abort, ready/flush stalls, either-end revoke, resubscribe, old updates, expiry and
in-flight budgets across reconnect. Admission still checks exact installation;
already admitted bytes remain outside recall guarantees.

## Proof coverage

Public publish/targeted/discovery postconditions retain soundness/uniqueness and
completeness against the entire connection table. Verified bidirectional indexes
link shortened snapshots to it. targeted_ids includes every requested current key;
selector independently applies membership/ownership/readiness/capabilities/limits.
Private state plus verified new/default/all mutators establish well_formed; cache
calls follow slot/current-generation checks. Bodies and requires/ensures were not
weakened or split by cfg. vstd HashMap specs remain explicit trust. Proof sources
were unchanged during review. Adapter maps/clocks/Tokio/queues/writer, Close execution
completeness/fairness and arbitrary async schedules are outside proof claims.

## Fresh checks

| Check | Result |
| --- | --- |
| Cargo workspace |125 passed:2 library, 99 binary, 4extensions, 13recipients, 7 state|
| Format/strict Clippy |exit 0/exit 0|
| Verus --no-cheating |99 verified, 0 errors|
| Mutations |23/23:8 state, 13 extended, 2 selector, each witness+intended proof failure|
| Shared HTTP/STOMP/extended |204 passed|
| Harness in same run |73 passed|
| Separate Rust regressions |10 passed|

No skips/xfail. Both final servers stopped cleanly/no forced kill; all 277 passed in
234.36s. An earlier run interrupted while correcting invalid-syntax expectations
is excluded. Cancellation witness failed before fix and passes with paused clocks.
[Summary/source hashes](review-data/2026-12-09-user-routing/summary.json),
[archive hashes](review-data/2026-12-09-user-routing/sha256.json); adjacent gzip logs
include Cargo/Clippy/Verus/contracts/regressions, both initial witnesses and 23 mutants.

Commands: workspace cargo test/fmt/Clippy, verify_verus.py, three mutation runners,
run_rust.py --suite all/regressions. Only loopback, disposable databases and synthetic
accounts. Java/reference/desktop checkout unchanged; Java not rerun. Performance
was not measured after review; [A/B](routing-performance.md) belongs exactly to 3f2ea9a,
not the new HEAD. [Index costs/remaining global work](user-routing.md).
