# Independent HTTP/auth review, 2026-12-05

Scope: the complete HTTP/auth diff, Cargo/lockfile, configuration, migration,
browser assets, runners, shared tests and documentation. WebSocket/STOMP, writers
and broader administration were outside this review.

## Revisions and method

- Base/main: `784da3ecb7521ffc0151ea0cb298c1c14f6bfe99`.
- Original head: `00916a37ace38516be9c0857542837bbce1cb139`, clean `codex/http-auth-sessions`.
- Reviewed commits: `80fa3f1d6a9757fb150a10f24bca9255d5e3a988`,
  `d056cebe5fdf8f7c77ef05daa125bbd2ec36b6ba`, `00916a37ace38516be9c0857542837bbce1cb139`.
- Java source: `2f027d88b2a6b4f77d2b100840072df17343d3d8`; JARv 3.5.1 SHA-256
  `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
  These are independent pins, not a reproducible-build claim.

Review traced HTTP → axum-login → backend → SQLite/Core and pinned session-library
source. Barriers and real Router/SQLite paths controlled concurrency, without random
sleeps. API expectations were exercised on disposable Java. Initial findings:
`reports/http-auth-review/initial-findings.md` (local, ignored).

## Findings and fixes

Initial findings were P2 relative to the selected HTTP contract. Matching Java alone
does not establish correctness; runner failures were independent of Java.

| Original location | Trigger/effect | Fix and regression |
| --- | --- | --- |
| http.rs:223–234 | Edge Java-trim username failed login; missing/duplicate fields produced 422 instead of redirect. Five new cases failed. | First field value, empty missing credentials, Java trim for username only; five shared cases confirmed by Java. |
| http.rs:347–363,410–464 | Null newPassword or absent/null delete username produced empty 400 instead of contract text. | Option fields with explicit invalid backend input; four shared cases verify response and unchanged credentials/access. Admin target remains Some. |
| auth.rs:145–151,588–600 | Lowercase reservations admitted Straße/STRASSE and sigma variants as separate accounts. | Uppercase keys on load/create, computed once; two shared cases and Rust before/after restart/delete. Pre-fix unit reproduced Applied versus Invalid. |
| run_reference.py:76–88 | Returning pytest success before shutdown could hide child crash/forced kill. | Check pre-stop state, exit, kill and metadata; 143 is allowed only after deliberate SIGTERM of a live JVM. |
| Java/lifecycle runners | Parent SIGTERM bypassed finally and leaked child/temp state. | Signal handler unwinds finally; real-child regression checks reaping/removal. |
| Both runners | Skipped/xfail JUnit or inherited PYTEST_ADDOPTS could masquerade as a full pass. | Nonempty JUnit without skip/error/failure; strip PYTEST_ADDOPTS; 15 runner regressions, four reproducing false success. |

Assertions were not weakened; shared tests use HTTP for setup/cleanup, with no
language branches or database reads. Exactly 11 WebSocket cases were deselected,
not skipped.

## Checked boundaries

Credential snapshots include immutable account ID/version, rechecked after Argon2.
Old results after change/deletion cannot register real Core logins. Durable SQL,
registry update and revoke are serialized; SQL failure does not revoke. A regression
holds the SQLite writer lock, cancels an accepted mutation's reply, releases the
lock and checks both logins revoked and the durable password after reopen.

A late saved session snapshot cannot restore rights because each request checks
Core LoginId and mutations recheck the actor. Router tests cover concurrent logins
with one cookie and a new login after logout; old cookies remain invalid. Current
enabled/role come from registry; external SQLite edits and role/enabled mutation
API are outside this stage.

Sessions/auth/CSRF/crypto use libraries; SQL logging is disabled and User Debug
hides credentials. Limits:64 KiB HTTP body, four hash jobs, 128 owner commands.
Core files match base and use the same bodies as Verus; no whole-async-system proof.
Fix commits: `bbe0a7b` (Unicode/cancellation), `d5acdbe` (form/errors),
`6b0ca9f` (runners), `41f6ce0` (concurrent Router tests).

## Reproduction and results

Run the Cargo check/build/test/fmt/Clippy, harness, SHA3, both HTTP runners,
lifecycle and Verus/mutation commands in [HTTP/auth](http-auth.md).
Sandbox-denied listen attempts failed before startup and are not test passes.
Python 3.9's urllib3/LibreSSL warning was not suppressed; responses/JUnit support
results. Runtime/shared fixes ended at 6b0ca9f and Router tests at
`41f6ce05547bf51465c1078af4e08b5492ca1888`; later edits were documentation.

| Check | Recorded result |
| --- | --- |
| Cargo check/build/fmt/Clippy with warnings denied | exit 0 |
| Cargo test |39 passed:13 selector, 7 state, 12 auth, 7 Router; no failed/ignored |
| Java HTTP |51 passed, 11 deselected, 0 skipped; `reports/java-buw_btm_/java.xml`; deliberate SIGTERM 143 |
| Rust HTTP |51 passed, 11 deselected, 0 skipped; `reports/rust-http-07nschth/rust.xml`; clean exit 0 |
| Lifecycle / harness / SHA3 |5 /19 /3 passed |
| Verus |66 verified, 0 errors; `reports/verus-final-41f6ce0.log` |
| Selector mutations |2/2; `reports/verus-mutations-n3hjg0__/summary.json` |
| State mutations |5/5; `reports/state-mutations-kx4i9pcr/summary.json` |

Both mutation baselines were 66/0; seven runtime witnesses exited 0 and intended
proof failures exited 1 with 65 verified/1 error. Production sources were unchanged.
Property budgets: four selector properties ×512, state 256 sequences, auth 128.
Logs and clean-head/merge evidence: `reports/http-auth-review/`, including `final.json`.
The local merge required passing checks, clean tree, unchanged reference, no competing
writer and main ancestry; `--ff-only`, no push/branch deletion/history rewrite.

No global session capacity/rate limiting or Core history compaction was established.
This review does not claim later WebSocket/writer, full API, durable sessions,
distributed revoke or GUI coverage. Java 500 for absent registration role was
intentionally not copied; malformed Rust JSON remains 400.

## Java bugs are not the contract

Reassessment distinguished selected response/Unicode compatibility from independent
correctness. A real combined-rule defect was reproduced: registering `"\tprobe_user"`,
`"probe_user\t"` or `"\u0000probe_user"` returned 200 in Java and old Rust, but exact
name/password login returned `302 /login?error` because login trimmed the name.
An enabled account must be usable with its own accepted name/password.
Observations: `reports/java-reference-policy/probe-results.json`; old Rust binary
SHA-256 `00fef3dc1d994f33e175e072f11b774d21b1bec1dd7f77e7b7b8a7811bc39ce7`.

Rust now rejects registration/bootstrap names changed by the shared login-normalization
helper, without silently renaming them. Internal characters and valid Unicode names
remain supported. The 51 shared cases stayed unchanged; separate regressions establish
correct behavior without patching Java or branching by language.

Two pre-fix tests reproduced inaccessible registration/bootstrap names in
`reports/http-auth-canonical-usernames/red-rust.log`. Regressions ensure no account
or reservation is created, later valid bootstrap succeeds, and NBSP, EM SPACE,
Cyrillic, emoji and internal-tab names retain exact usable identity. Existing
inaccessible accounts are not automatically migrated. Follow-up checks/merge are
recorded separately in `reports/java-reference-policy/final.json`; the earlier
review result remains historical.
