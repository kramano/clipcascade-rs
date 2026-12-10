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

7. **P2: hosted cancellation-test failure.** Initial Check and Container amd64 runs fail `lifecycle_last_quota_concurrent_creation_failure_and_cancellation`. Its independent SQLite writer can collide with the owner's deferred read-to-write transaction upgrade; a dropped waiter does not promise successful SQL in the presence of an unrelated writer. Replace the lock-based schedule with the existing test-only owner commit barrier, retaining strict creation and quota assertions. No retries or weakened success assertions.

## Review boundaries

The observed Java quota overbooking is runtime evidence. Nullable-age and overflow deviations are source/invariant based. Existing shared deletion success, live Unicode uniqueness and session revocation assertions remain; only the Java tombstone expectation moves to the strict immediate-reuse contract. Verus covers actual `can_create`/`should_purge` bodies, not SQL, HTTP or async execution. Existing migrations, Java source/JAR pins and client source are unchanged.

The client dependency failure remains an accepted client limitation. Preserve the server-free reproducer and test-only working pins. No TLS-library investigation, upstream issue, production dependency change, publication or release is part of this review.

## Fixes and independent account audit

Findings 1–3 and 5 are fixed in the runner: SIGTERM unwinds cleanup; the owned child is resumed before Docker cleanup; independent cleanup attempts preserve shutdown and private-data removal after Docker failure; partial client startup is tracked; daemon failure is not mistaken for container absence. Restart requires two 302 responses, clean shutdown is mandatory, and new suspended-transfer markers follow `waitpid` stopped-state acknowledgement. Image reception waits for exact decoded dimensions and RGBA bytes, including when the previous clipboard is already PNG. Eight harness cases exercise failure gates, resumed-child behavior and stale-image polling.

Finding 4 is covered by `lifecycle_name_reuse_rejects_verified_callbacks_and_keeps_lockout`, for both delete and rename. An already verified old credential callback cannot admit after reuse; the old principal remains denied; the new account receives a distinct stable ID, remains locked until explicit unlock, and retains its identity over restart. Existing strict wire regressions cover live Unicode uniqueness and durable old-cookie denial after crash/restart. No production server defect was confirmed by this review, so its executable code and proof bodies are unchanged from the account-policy input.

The actual path is `http::register_user` → trusted proxy resolver → `Backend::create_user_from` → serialized `Command::Create` → `lifecycle::insert` transaction → registry insertion. The single owner/SQLite connection serializes authoritative count and insert; disabled USER rows count, ADMIN does not, failed/cancelled HTTP waiters cannot consume phantom quota. Creation validates role/name before hashing and rechecks administrator authority in the owner. Lowered caps retain existing accounts. Invalid/overflowing configuration fails parsing.

Login activity is written only by successful `Command::Admit`, after account/version and one-use owner-bound lockout-ticket checks. Activity and optional durable grant share a transaction; failure revokes local admission. Password timestamp/version/hash use one SQL statement. Cookie restoration renews the grant's nanosecond expiry but never the account's second-based activity; ordinary principal lookups do not write activity. Signup IP uses the same trusted-proxy resolver as login; malformed trusted metadata yields unknown signup IP, while login rejects it.

Migration 0003 adds nullable fields; the migration regression applies it over real 0001/0002 SQLite state, compares old migration checksums, and retains unknown age under purge. Purge is disabled by default, uses strict `< cutoff`, positive login before positive signup, retains unknown age and ADMIN, and rolls back prior deletes/grant cascades on a later SQL failure. Timeout subtraction saturates. Purge completes before registry construction. AUTOINCREMENT plus credential versions and grant FK checks prevent deletion/reuse from transferring rights; registry/Core revocation completes before acknowledgement. Username lockout is independent of the live account ID and is not reset by reuse.

The shared-test edits remove only deleted-name reservation assertions. Successful deletion, live `Straße`/`STRASSE` and `σ`/`ς` uniqueness, active unrelated users, failed deleted-user login and session/socket revocation remain. Strict lifecycle tests make immediate reuse and old-cookie denial explicit, without language branches, skips or xfails.

Finding 6 is fixed in README, compatibility, structure and the current backlog. Historical experiment counts/reports remain unchanged. Compose still accepts service `environment` overrides for the new `CLIPCASCADE_*` settings; no new defaults enable purge and no production TLS dependency was added.

## Validation and disposition

Integrated executable/test revision: `c04859f54ee32ca672c02b49a3b55d2347974b3b`; final runner cleanup revision: `62ff944456ac44a1563c04e89fe872f09ee359a9` (final smoke evidence below). Later report/documentation changes do not alter those executable sources. Required hosted workflows must still pass on the final branch/main SHA before the merge cycle is complete.

Local validation in progress; implementation-run evidence remains historical. Merge remains blocked until required checks complete successfully.


## Fresh stock-client P2P result

Two fresh runs passed on the integrated Rust binary; the second exercises the final partial-startup cleanup correction. Retained [run identity](evidence/account-policy-p2p-review/stock-rust/run.json), [events](evidence/account-policy-p2p-review/stock-rust/events.json) and [artifact hashes](evidence/account-policy-p2p-review/stock-sha256.json) describe the final run. Binary SHA-256: `17b7eef6565d9c1599acb5947434c9f75dc8badd2dd8aef2cb05d2623d1355a0`. Both containers verified all 49 release Python/requirements/packaging files against archive SHA-256 `6d2a01646e29c48cf97a5a58d2cc9ab22b26009dad8bd8ede7920ee249ebfd92`. Image `sha256:7c1872a0499a8f8277f5f57c72177cc49486fb66a6bf72289975ae65a7edc083` and its dependency freeze are retained.

Ordinary stock login/KDF/GCM/data-channel/decrypt paths ran unchanged. Independent recipient checks matched Unicode text bytes, 17×13 decoded RGBA pixels and file names/bytes in both directions. New random markers arrived both ways while the owned server child was acknowledged stopped, before SIGCONT. Client restart and explicit fresh login after memory-session server restart produced five distinct UUIDs. Both old cookies received 302; this is not automatic reauthentication or revocation of an already open direct channel. Shutdown was exit 0 without forced kill; port, both containers and private runtime were removed, with no cleanup errors.

Command (from the review checkout):

```sh
.venv/bin/python tools/p2p_client_e2e/run.py \
  --archive /private/tmp/clipcascade-p2p-client-e2e-linux.tar.xz \
  --docker-config /private/tmp/clipcascade-review-docker-config \
  --output reports/stock-rust-final
```

Only allowlisted identity/events/signaling/packet metadata are committed. Raw consoles stay in ignored reports; ephemeral profiles/captures were destroyed. No passwords, keys, cookies, ICE credentials, complete SDP or personal clipboard were exported into the committed evidence. No global Docker context, unrelated container or normal client profile was changed.

The original Java stock control was inspected, not rerun by this review. Its identical fixture path and unchanged client-file hashes remain comparable within the original local bridge profile. Asset 3.5.1 / UI 3.5.0 / package 3.2.0 labels remain distinct. The independent server-free DTLS failure with pyOpenSSL 26.5.1 / cryptography 51.0.1 and working test pair 24.3.0 / 44.0.3 remain historical evidence; exact root cause is unknown. Pins apply only to this test image, not production or general client recommendations. No physical-host, NAT/TURN, Android, public TLS or wider-OS coverage is claimed.
