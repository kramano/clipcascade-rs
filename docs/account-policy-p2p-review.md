# Account policy and stock P2P independent review

## Inputs and integration

- Remote main fetched on 2026-12-10: `d7c8b7b99428a7e5ec6daf71036feaa1ce6d4425`.
- Account policy input: `13a2ada46c118707f9d848206663e4cb20ea7a3d`, imported from `/private/tmp/clipcascade-account-lifecycle`.
- Stock client input: `0eb34253fa4eb59607a203072e6e4b3cc4433039`, imported from `/private/tmp/clipcascade-p2p-client-e2e`.
- Isolated clone: `/private/tmp/clipcascade-account-policy-p2p-review`, branch `codex/account-policy-p2p-review`. Both inputs merged without conflicts, preserving ancestry. The shared checkout was clean and remains untouched during review.

## Findings recorded before fixes

1. **P2: incomplete P2P runner cleanup.** A Docker exception in cleanup bypasses server shutdown and private-directory removal. SIGTERM has no unwind handler. A timed-out `docker run` can also create a container before it is tracked. The server must be resumed/stopped even when client/container cleanup fails; every owned resource needs an independent cleanup attempt and failures must fail the result.
2. **P2: restart/teardown observations are not gates.** The runner records old-cookie statuses, shutdown cleanliness and removal facts without asserting them. It can report success after unexpected session survival or forced shutdown. Require the expected observations and reject incomplete cleanup.
3. **P2: SIGSTOP evidence lacks stopped-state acknowledgement.** The runner sends SIGSTOP and immediately starts generating markers. Wait for the owned child's stopped status before generating either new marker, retain this fact, and guarantee SIGCONT on errors/interruption.
4. **P2: name-reuse regression gap.** Tests cover stale cookies and stable IDs after purge, but no focused regression combines immediate delete/rename reuse with an in-flight verified credential callback or retained username lockout. Add owner-level schedules that prove those boundaries, including restart/grant behavior where applicable.
5. **P2: image receive race.** Waiting only for a PNG signature can read the preceding direction's image from the recipient clipboard and fail before the new image arrives. Wait for exact decoded dimensions/pixels within the existing deadline, not merely any PNG.
6. **P3: current-state documentation is stale after combination.** Compatibility/backlog still exclude all real-client WebRTC evidence. Link the bounded Linux package result without expanding it to physical hosts, NAT/TURN, public TLS, Android, automatic reauthentication or direct-channel revocation.

## Review boundaries

The observed Java quota overbooking is runtime evidence. Nullable-age and overflow deviations are source/invariant based. Existing shared deletion success, live Unicode uniqueness and session revocation assertions remain; only the Java tombstone expectation moves to the strict immediate-reuse contract. Verus covers actual `can_create`/`should_purge` bodies, not SQL, HTTP or async execution. Existing migrations, Java source/JAR pins and client source are unchanged.

The client dependency failure remains an accepted client limitation. Preserve the server-free reproducer and test-only working pins. No TLS-library investigation, upstream issue, production dependency change, publication or release is part of this review.

## Validation and disposition

Pending fixes and integrated checks; implementation-run evidence is historical and is not a final combined pass. Merge is blocked until required checks complete successfully.
