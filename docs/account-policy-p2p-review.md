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

8. **P2: legacy revoked-upgrade test omits TCP reset handling.** [Container protocol job](https://github.com/kramano/clipcascade-rs/actions/runs/48483944729/job/148938145368) on `962e865` failed with `ConnectionResetError` after acknowledged logout; 492 other cases passed. The duplicated legacy assertion only accepts WebSocket close exceptions, whereas the existing strict `assert_connect_rejected` helper also recognizes TCP reset/broken pipe and explicitly rejects CONNECTED, timeout and other I/O errors. Reuse that tested helper; do not retry or relax the revoked-admission requirement.

## Review boundaries

The observed Java quota overbooking is runtime evidence. Nullable-age and overflow deviations are source/invariant based. Existing shared deletion success, live Unicode uniqueness and session revocation assertions remain; only the Java tombstone expectation moves to the strict immediate-reuse contract. Verus covers actual `can_create`/`should_purge` bodies, not SQL, HTTP or async execution. Existing migrations, Java source/JAR pins and client source are unchanged.

The client dependency failure remains an accepted client limitation. Preserve the server-free reproducer and test-only working pins. No TLS-library investigation, upstream issue, production dependency change, publication or release is part of this review.

## Fixes and independent account audit

Findings 1–3 and 5 are fixed in the runner: SIGTERM unwinds cleanup; the owned child is resumed before Docker cleanup; independent cleanup attempts preserve shutdown and private-data removal after Docker failure; partial client startup is tracked; daemon failure is not mistaken for container absence. Restart requires two 302 responses, clean shutdown is mandatory, and new suspended-transfer markers follow `waitpid` stopped-state acknowledgement. Image reception waits for exact decoded dimensions and RGBA bytes, including when the previous clipboard is already PNG. Eight harness cases exercise failure gates, resumed-child behavior and stale-image polling.

Finding 4 is covered by `lifecycle_name_reuse_rejects_verified_callbacks_and_keeps_lockout`, for both delete and rename. An already verified old credential callback cannot admit after reuse; the old principal remains denied; the new account receives a distinct stable ID, remains locked until explicit unlock, and retains its identity over restart. Existing strict wire regressions cover live Unicode uniqueness and durable old-cookie denial after crash/restart. No production server defect was confirmed by this review. Production behavior and proof bodies remain unchanged from the account-policy input; a `cfg(test)` owner commit hook was added for finding 7.

The actual path is `http::register_user` → trusted proxy resolver → `Backend::create_user_from` → serialized `Command::Create` → `lifecycle::insert` transaction → registry insertion. The single owner/SQLite connection serializes authoritative count and insert; disabled USER rows count, ADMIN does not, failed/cancelled HTTP waiters cannot consume phantom quota. Creation validates role/name before hashing and rechecks administrator authority in the owner. Lowered caps retain existing accounts. Invalid/overflowing configuration fails parsing.

Login activity is written only by successful `Command::Admit`, after account/version and one-use owner-bound lockout-ticket checks. Activity and optional durable grant share a transaction; failure revokes local admission. Password timestamp/version/hash use one SQL statement. Cookie restoration renews the grant's nanosecond expiry but never the account's second-based activity; ordinary principal lookups do not write activity. Signup IP uses the same trusted-proxy resolver as login; malformed trusted metadata yields unknown signup IP, while login rejects it.

Migration 0003 adds nullable fields; the migration regression applies it over real 0001/0002 SQLite state, compares old migration checksums, and retains unknown age under purge. Purge is disabled by default, uses strict `< cutoff`, positive login before positive signup, retains unknown age and ADMIN, and rolls back prior deletes/grant cascades on a later SQL failure. Timeout subtraction saturates. Purge completes before registry construction. AUTOINCREMENT plus credential versions and grant FK checks prevent deletion/reuse from transferring rights; registry/Core revocation completes before acknowledgement. Username lockout is independent of the live account ID and is not reset by reuse.

The shared-test edits remove only deleted-name reservation assertions. Successful deletion, live `Straße`/`STRASSE` and `σ`/`ς` uniqueness, active unrelated users, failed deleted-user login and session/socket revocation remain. Strict lifecycle tests make immediate reuse and old-cookie denial explicit, without language branches, skips or xfails.

Finding 6 is fixed in README, compatibility, structure and the current backlog. Historical experiment counts/reports remain unchanged. A fresh [Compose config check](evidence/account-policy-p2p-review/compose-overrides.json) confirms service `environment` overrides for the new `CLIPCASCADE_*` settings; no new defaults enable purge and no production TLS dependency was added.

## Validation and disposition

Initial integrated checks ran on `c04859f54ee32ca672c02b49a3b55d2347974b3b`; final Rust executable revision is `e68f3ce64175576969b73d33cd42881c1541eecf`; final shared-test correction is `ea9dfb0d0c7eaaf4e46e3fef3ea31161512577ff`, including the runner cleanup correction and deterministic cancellation test. Later report/documentation changes do not alter those sources. Required hosted workflows must still pass on the final branch/main SHA before the merge cycle is complete.

Fresh local checks are summarized below; detailed commands, per-run identities, log hashes and JUnit counts are in [local checks](evidence/account-policy-p2p-review/local-checks.json). The implementation-only reports are historical, not substituted for these combined checks.

| Command / check | Result |
| --- | --- |
| `cargo fmt --all -- --check`; `rustfmt --edition 2024 --check server/src/*tests.rs server/src/auth_sessions.rs` | Passed |
| `cargo clippy --workspace --all-targets --locked --offline -- -D warnings` | Passed, including after the cancellation correction |
| `cargo test --workspace --locked --offline` | 200 passed; corrected cancellation case also passed separately |
| `cargo package -p clipcascade-rs --locked --offline`; `cargo build --workspace --locked --offline` | Passed; final hosted Rust job also passed package validation |
| `python3 tools/verify_verus.py` | 198 verified, 0 errors |
| `python3 tools/check_account_policy_mutations.py` | 3/3 compiled witnesses; named proof obligations rejected |
| `.venv/bin/python tools/run_rust.py --suite all` | 493 passed, no skips |
| Same runner `--suite regressions` | 18 passed |
| `.venv/bin/python tools/run_reference.py --http-only` | 122 passed, 177 non-HTTP cases explicitly deselected |
| `.venv/bin/python tools/check_http_lifecycle.py` | 6 passed |
| `.venv/bin/python tools/run_account_lifecycle.py --server rust` / `--server java` | 8 / 8 passed |
| Lifecycle `--suite regressions`, Rust / Java | 3 passed / 3 expected reference failures; no skips/xfails |
| `.venv/bin/python tools/run_lockout.py --server rust`, shared / regressions | 5 / 3 passed |
| `.venv/bin/python tools/run_sessions.py --server rust`, P2S / `--mode p2p` | 25 / 12 passed |
| `.venv/bin/python tools/run_rust_p2p.py --suite all` / `--suite races` | 40 / 10 passed |
| Strict revoked-upgrade helper harness | 13 passed, including negative guards |
| Focused legacy logout/late-CONNECT, Rust / Java | 1 passed / 1 reference failure (data frame instead of close) |
| Stock-client smoke on final rebuilt binary | Passed; identity and bounds below |

[Core validation](evidence/account-policy-p2p-review/core-validation.json) records source hashes and proof boundaries. `can_create` and `should_purge` have no input-domain restrictions, `assume` or `external_body` shortcuts; the actual SQLite owner calls these library functions. Independent runtime properties use widened arithmetic and independent option filtering. SQL, asynchronous execution, libraries and network transport are not proved. [Reference results](evidence/account-policy-p2p-review/lifecycle-reference.json) retain the exact Java quota/name-reuse failures.

Local tooling notes: the host Python helper emits its existing urllib3/LibreSSL warning; client containers use Python 3.12/OpenSSL. A shell `shasum` attempt failed to initialize the host Perl locale, so Python hashlib supplied hashes. Empty private Docker config lacked Compose plugin discovery, so the installed Docker Desktop Compose executable was used directly for the read-only override check. None of these observations is a product failure or a reason to weaken a gate.

The initial hosted [Check](https://github.com/kramano/clipcascade-rs/actions/runs/48481170344) and [Container](https://github.com/kramano/clipcascade-rs/actions/runs/48481170357) runs exposed finding 7 on amd64 (the same assertion failed in three jobs). A controlled two-connection SQLite witness reproduced `database is locked` when upgrading the reader while an independent writer holds its transaction. The corrected test drops the waiter immediately after mailbox acceptance, then waits for the actual owner commit barrier and observes registry completion/quota. It introduces no production retry, changes no assertion to accept failure, and does not weaken the transaction policy. Local focused checks pass, and the corrected [hosted Rust job](https://github.com/kramano/clipcascade-rs/actions/runs/48482067158/job/148931831220) passed tests/package. Those older workflows were subsequently superseded; the final report-bearing SHA gates integration.


Finding 8 reuses the existing language-independent closure helper in the legacy case. [Focused evidence](evidence/account-policy-p2p-review/revoked-upgrade.json) records a Rust pass, all 13 helper guards passing, and a Java failure because a data frame arrived after logout. The fresh probe did not retain that payload, so it does not independently identify its STOMP command. The prior [integration review](parallel-integration-review.md) separately recorded Java's late-CONNECT defect. The helper still rejects data frames, timeout and unrelated I/O errors; recognizing a TCP reset as closure does not admit a revoked connection. Initial attempts to start this focused local runner were blocked by sandbox loopback restrictions and an empty leftover report directory; the reviewed network run used new disposable instances and clean shutdown.

## Fresh stock-client P2P result

Three fresh runs passed during integration: after the initial runner fixes, after partial-startup cleanup, and after rebuilding with the final test-only owner hook. The retained evidence is the last run on `e68f3ce64175576969b73d33cd42881c1541eecf`. Retained [run identity](evidence/account-policy-p2p-review/stock-rust/run.json), [events](evidence/account-policy-p2p-review/stock-rust/events.json) and [artifact hashes](evidence/account-policy-p2p-review/stock-sha256.json) describe the final run. Binary SHA-256: `b389d3456f0221675ea31df70b34b52b7bb7d15b312e5727027af8ffa1d1bdda`. Both containers verified all 49 release Python/requirements/packaging files against archive SHA-256 `6d2a01646e29c48cf97a5a58d2cc9ab22b26009dad8bd8ede7920ee249ebfd92`. Image `sha256:7c1872a0499a8f8277f5f57c72177cc49486fb66a6bf72289975ae65a7edc083` and its dependency freeze are retained.

Ordinary stock login/KDF/GCM/data-channel/decrypt paths ran unchanged. Independent recipient checks matched Unicode text bytes, 17×13 decoded RGBA pixels and file names/bytes in both directions. New random markers arrived both ways while the owned server child was acknowledged stopped, before SIGCONT. Client restart and explicit fresh login after memory-session server restart produced five distinct UUIDs. Both old cookies received 302; this is not automatic reauthentication or revocation of an already open direct channel. Shutdown was exit 0 without forced kill; port, both containers and private runtime were removed, with no cleanup errors.

Command (from the review checkout):

```sh
.venv/bin/python tools/p2p_client_e2e/run.py \
  --archive /private/tmp/clipcascade-p2p-client-e2e-linux.tar.xz \
  --docker-config /private/tmp/clipcascade-review-docker-config \
  --output reports/stock-rust-checked
```

Only allowlisted identity/events/signaling/packet metadata are committed. Raw consoles stay in ignored reports; ephemeral profiles/captures were destroyed. No passwords, keys, cookies, ICE credentials, complete SDP or personal clipboard were exported into the committed evidence. No global Docker context, unrelated container or normal client profile was changed.

The original Java stock control was inspected, not rerun by this review. Its identical fixture path and unchanged client-file hashes remain comparable within the original local bridge profile. Asset 3.5.1 / UI 3.5.0 / package 3.2.0 labels remain distinct. The independent server-free DTLS failure with pyOpenSSL 26.5.1 / cryptography 51.0.1 and working test pair 24.3.0 / 44.0.3 remain historical evidence; exact root cause is unknown. Pins apply only to this test image, not production or general client recommendations. No physical-host, NAT/TURN, Android, public TLS or wider-OS coverage is claimed.


## Final integration gate

The final Rust source SHA is `e68f3ce64175576969b73d33cd42881c1541eecf`; shared tests additionally include `ea9dfb0d0c7eaaf4e46e3fef3ea31161512577ff`. Its earlier hosted [Check](https://github.com/kramano/clipcascade-rs/actions/runs/48482067158) and [Container](https://github.com/kramano/clipcascade-rs/actions/runs/48482067092) runs are distinct from the initial failed runs. They and the `962e865` runs were superseded after capturing the test findings; they are not final green evidence. This report and its evidence are subsequent documentation-only changes. The report-bearing commit must pass the existing Check and non-publishing Container workflows before fast-forward integration; the same SHA must then complete the main push workflows. Follow [review-branch runs](https://github.com/kramano/clipcascade-rs/actions?query=branch%3Acodex%2Faccount-policy-p2p-review) and [main runs](https://github.com/kramano/clipcascade-rs/actions?query=branch%3Amain).

All review findings have fixes or explicit accepted boundaries; no feature work is deferred under the guise of a successful check. The known client TLS dependency incompatibility is an accepted limitation, not a merge blocker. No crate, GHCR image or release publication is authorized by this integration. Main was refreshed before finalization and remained `d7c8b7b99428a7e5ec6daf71036feaa1ce6d4425`; both feature inputs remain ancestors of the integration branch. Final main SHA, post-merge CI run IDs and clean-checkout confirmation are recorded in the task completion response, because this report is itself part of that final commit.
