# Upstream open issues: applicability to the Rust server

Review date: **2026-12-09** (America/Argentina/Buenos_Aires). GitHub inventory
retrieved at approximately **23:35–23:39 UTC**. Rust implementation under review:
`0bf1503e801264490c90752c806a11d1f704218f`, the supplied main baseline.
This is analysis, not authorization to implement the proposed tasks.

Integration note: the baseline and unmerged-task statuses below are the original
snapshot, not current feature status. Durable sessions, the lockout core and the
Java P2P contract were subsequently integrated; see the
[completed-task review](completed-tasks-review.md). This does not establish a fix
for any client issue, and HTTP lockout/P2P adapters remain unimplemented at the documentation audit
revision `c125bd07c6eea9f64066316ed0cc29680ff4a2ef`. This audit did not refresh
GitHub issue/PR state or comment counts.

## Findings

At that retrieval there were **12 open issues**, not 21: GitHub's repository issues endpoint also
returned **9 open pull requests**. No open issue is established as fully fixed
by this Rust server. Most describe local client behavior, packaging or access
through an edge proxy. Existing Rust server guarantees are useful prerequisites,
but cannot fix clipboard monitoring, desktop focus, local credential storage or
TLS client-certificate presentation.

The strongest directly relevant product gaps are a usable browser clipboard
workflow (#134), a tested HTTPS/reverse-proxy deployment (#198 context), and a
diagnosis separating client credential/key retention from server session recovery
(#199). Android #98 motivates a real mobile lifecycle test, not a claim that
changing server language cures Android service termination.

SQLite is sufficient for v1. PostgreSQL and an external STOMP broker remain
optional deployment profiles, not blockers. No issue here establishes a need for
email/OTP, multi-node operation or server-side plaintext clipboard history.

## Inventory method and provenance

- Used the connected GitHub `fetch` and `fetch_issue_comments` tools, read-only.
  Request: `GET /repos/Sathvik-Rao/ClipCascade/issues?state=open&per_page=100&page=N&sort=created&direction=asc`.
  Page 1 returned 21 objects; page 2 returned `[]`. Excluded every object with
  `pull_request`: **145, 147, 163, 167, 171, 180, 192, 193, 197**.
- Independent search `repo:Sathvik-Rao/ClipCascade is:issue is:open` returned
  `total_count=12`, `incomplete_results=false`, and the same 12 IDs. These two
  reads support completeness of this snapshot; GitHub reads are not atomic.
- Read every issue body and **all 45 comments** across the six issues with
  comments (98:27, 102:3, 131:1, 135:8, 152:1, 156:5). The other six had zero.
  Read relevant closed #99, #124, #143 and their comments, plus PR descriptions
  and merge state for #153, #157, #171, #188, #197. #171 and #197 had no returned
  discussion/review comments. Linked videos/screenshots were not inspected.
- [Machine-readable inventory](evidence/upstream-issues-2026-12-09.json) records
  query, timestamps, all IDs, expected/read comment counts, comment permalinks
  and related PR identities. It deliberately does not copy comment bodies,
  signed attachment URLs, credentials or email notification tokens.
- [Upstream main at retrieval](https://github.com/Sathvik-Rao/ClipCascade/commit/2f027d88b2a6b4f77d2b100840072df17343d3d8)
  resolved to **the same SHA as our source pin**,
  `2f027d88b2a6b4f77d2b100840072df17343d3d8` (commit date 2026-11-08).
  Verified the local read-only source checkout's HEAD separately. That main
  source match does not make every older report reproducible on that source.
- [Reference manifest](../reference/java/manifest.json) independently pins release
  JAR **v3.5.1**, SHA-256
  `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.
  No Java process was run in this review; no source-to-JAR reproducibility claim.

## Complete issue mapping

Primary components are mutually exclusive for counting: **6 client-only,
2 mixed, 2 deployment, 1 support/question, 1 unclear, 0 server/protocol**.
“Mixed” includes an optional server extension suggested in discussion, or a
client requirement interacting with deployment; it does not establish a server bug.

Status vocabulary: **implemented with test evidence**, **partial**,
**in progress in an unmerged task**, **missing/applicable**,
**not applicable to server/our architecture**, **insufficient evidence**.
An issue can have separately labelled subrequirements. None merits the first
status as a whole; evidence-backed existing server subfeatures appear below.

| Issue and substance | Component / applicability | Status in Rust baseline, evidence and proposed action |
| --- | --- | --- |
| [#98 Android monitoring becomes inactive](https://github.com/Sathvik-Rao/ClipCascade/issues/98) | Client-only; server lifecycle and size limits are adjacent | **Not applicable to server/our architecture** for native monitoring; **insufficient evidence** for a server cause. Reports include false alarms, process death, and one-way sync in both P2P/P2S. Local `ScheduleService.kt` ping/pong is not a server heartbeat. Keep mobile suspend/reconnect/large-clip testing; do not mark fixed by Rust. See detailed analysis. |
| [#102 iOS client](https://github.com/Sathvik-Rao/ClipCascade/issues/102) | Mixed: client feature; comment proposes latest-clipboard REST API | **Not applicable to server/our architecture** for an iOS app; **missing/applicable only if separately selected** for a REST/latest-item extension. Existing relay is not an offline mailbox. Investigate client-side browser/Shortcuts feasibility after v1; no automatic API/history/APNS work. |
| [#131 HTTP/SOCKS5 client proxy](https://github.com/Sathvik-Rao/ClipCascade/issues/131) | Client-only | **Not applicable to server/our architecture**. Body specifically requests outbound proxy use in corporate networks. The only reply promises consideration, not implementation. A reverse-proxy server recipe does not add SOCKS support to clients. Track upstream/client work only. |
| [#134 Chromebook/Chrome use](https://github.com/Sathvik-Rao/ClipCascade/issues/134) | Support/question; browser UI is relevant | **Partial**: authenticated HTTP/P2S backend exists; **missing/applicable**: usable browser clipboard UI. Rust `http::home` only shows signed-in text/logout. Upstream's page has manual broadcast, explicitly limited to peers with encryption off. No extension or automatic clipboard monitoring is established. A minimal browser workflow is a useful separate task. |
| [#135 KDE Wayland focus/popups](https://github.com/Sathvik-Rao/ClipCascade/issues/135) | Client-only | **Not applicable to server/our architecture**. Fedora 43/KDE 6.5.2, desktop 3.0.0; final reporter comment says fixed without updating the client, possibly compositor changes. #124/#153/#171 give context, not proof of a universal fix. Retest affected client/environment before client changes. |
| [#152 Android Shizuku and SOCKS5](https://github.com/Sathvik-Rao/ClipCascade/issues/152) | Client-only; two independent requests | **Not applicable to server/our architecture**. Shizuku portion is present in upstream via merged #188 and `ShizukuPermissionsModule.kt`; SOCKS5 portion is not shown solved by that PR/comment. Group its proxy portion with #131 and permission portion with #98. Do not describe Shizuku as a Rust feature or service-liveness fix. |
| [#156 X11 autostart selects Wayland tools](https://github.com/Sathvik-Rao/ClipCascade/issues/156) | Client-only | **Not applicable to server/our architecture**. Reports 3.0.0 and later 3.2.0, successful outbound transfer but failed local `wl-copy`. Source still gates paste on `XMODE && is_x_clipboard_owner`; open #171 proposes removal. #157 closed unmerged. No server rewrite can select the local clipboard tool. |
| [#194 AUR package lacks python-pyfiglet](https://github.com/Sathvik-Rao/ClipCascade/issues/194) | Deployment: desktop packaging | **Not applicable to server/our architecture**. Reporter supplies a `yay` dependency-resolution failure. Rust runtime has no Python desktop dependencies. Current AUR package state not independently checked; direct client-packaging maintainer follow-up, not a Cargo dependency change. |
| [#195 use uv rather than system Python packages](https://github.com/Sathvik-Rao/ClipCascade/issues/195) | Deployment: desktop install docs | **Not applicable to server/our architecture**. A suggested client install workflow, not server failure evidence. Command in issue misspells `--with-requirements`; isolated Python still needs native GUI/clipboard dependencies. Evaluate upstream client install instructions, not Rust runtime installation. |
| [#196 raise Python minimum / resolver failure](https://github.com/Sathvik-Rao/ClipCascade/issues/196) | Client-only: Python dependency metadata | **Not applicable to server/our architecture**. Pinned desktop `pyproject.toml` says `>=3.8`, with aiortc markers; actual source also has aiortc 1.14.0 for Python >=3.14, contrary to the issue's appended agent analysis implying none. Exact resolver scenario unverified. Our separate Python test tooling is not that desktop package. |
| [#198 client certificates / mTLS edge](https://github.com/Sathvik-Rao/ClipCascade/issues/198) | Mixed: client TLS + deployment | **Not applicable to server/our architecture** for presenting client keys; **partial** for Rust deployment (secure-cookie/origin controls exist; HTTPS edge profile unverified). Draft #197 is unmerged. Preserve normal account authentication behind an optional mTLS edge; test deployment, do not implement native TLS client-key handling in Rust server. |
| [#199 saved password still prompts](https://github.com/Sathvik-Rao/ClipCascade/issues/199) | Unclear; likely client auth/key storage with possible session-restart contribution | **Insufficient evidence**. One sentence, no versions, encryption/keyring settings, restart sequence or logs. A is **in progress in an unmerged task** for server-side restart recovery only. Client code intentionally gates auto-login by encryption state; A cannot repair inaccessible client credentials or reconstruct encryption keys. Diagnose before assigning a server fix. |

## Applicable and easily confused cases

### #199: three different kinds of persistence

1. Account/password persistence already exists in SQLite. The fresh Rust test
   `auth::tests::durable_credentials_survive_restart_without_rebootstrapping`
   passes. This says nothing about HTTP cookie survival.
2. HTTP session persistence is absent from the baseline:
   [http.rs](../server/src/http.rs) constructs `MokaStore` in `router`;
   [auth.rs](../server/src/auth.rs) binds authorization to the live Core. A server
   restart loses the in-memory session. The Java source's
   [SessionPersistenceConfiguration][java-sessions] instead supplies an optional
   JDBC store; it is independently configurable, not a requirement for PostgreSQL.
3. Saved client login material and the encryption key belong to the client.
   [Desktop `authenticate_and_connect`][desktop-app] first tries a saved cookie
   only when encryption is disabled or the derived key exists. Automatic
   password login is gated on encryption being disabled. Successful encrypted
   login clears the saved password field. [Desktop configuration][desktop-config]
   also handles inaccessible keyrings and deliberately avoids replacing older
   credentials with empty data. [Android `App.js`][android-app] saves the password
   value only when `save_password` is true **and encryption is off**.

The desktop login UI also explicitly labels local password storage as working
only with encryption disabled (`gui/login.py`, the `save_password_label`).
Those are observed source conditions, not a reproduction of #199. They support
a concrete diagnostic matrix: same client/profile, client restart with server
alive; then server restart; then explicit logout/expiry; repeat encryption on/off
and credential-store available/unavailable. Record whether cookie reuse failed,
credentials could not be loaded, or the encryption key was missing. Never log
the cookie, password, digest or key. Keep the original user's unknown settings
unknown; do not recommend disabling encryption as the fix.

Task A should reduce repeated login caused specifically by server restart when
valid client material remains. It should not suppress login after revoke/expiry.
No open issue supplies evidence requiring a server password-retrieval endpoint.

### #98: local monitoring is not transport liveness

The [v3.1.0 update suggestion](https://github.com/Sathvik-Rao/ClipCascade/issues/98#issuecomment-3162353882)
was followed by continuing reports. The thread contains both false inactive
notifications and actually missing service processes; it cannot be assigned one
root cause. An [August report](https://github.com/Sathvik-Rao/ClipCascade/issues/98#issuecomment-3236699143)
also failed in P2S, so implementing a P2P adapter alone is not a remedy.

The [July 2026 investigation](https://github.com/Sathvik-Rao/ClipCascade/issues/98#issuecomment-5114173856)
reports Android 13/MIUI, mobile 3.2.0, server image 0.7.0, measured React Native
main-thread activity, overnight process disappearance and successful transfers
while alive. Its causal explanation remains a hypothesis; measurements were
reported by the commenter and not repeated here. Later merged #188 changed
Android service handling. Neither the old report nor the PR description proves
the present v3.5.1 client is fixed on affected devices.

In current pinned [ScheduleService.kt][android-schedule], the inactive check
writes `echo=ping` to a local AsyncStorage bridge and polls for `pong`. Changing
Rust's WebSocket heartbeat does not answer that local handshake. A server cannot
restart a killed Android foreground service or grant clipboard permissions.

Rust receive limits and bounded queues are useful **partial protection**, not an
Android crash guarantee. Limits use declared original content size; the server
relays opaque encrypted data and does not validate the decrypted/decompressed
clipboard against Android's actual allocation limits. A local copy can fail
before any server send. The normal legacy sender echo is also exempt from its
receive-limit filter. Do not market receive limits as a hard bound on all device
clipboard memory. The exact 900,000-byte setting suggested in the issue is not
a universal limit for every device.

### #134 / #102: browser relay versus stored latest clipboard

Rust's authenticated [home handler](../server/src/http.rs) has no clipboard UI.
The pinned [upstream page][java-index] does offer a manual text broadcast but
warns it only works with encryption disabled on other devices. Therefore even
copying that page would not establish general encrypted browser interoperability.

A browser client can use the existing authenticated P2S protocol; this is a useful
UI/E2E task with explicit permissions and encryption handling. It does not require
a new server plaintext endpoint. A latest-item REST/Shortcuts service, suggested
in a [#102 comment](https://github.com/Sathvik-Rao/ClipCascade/issues/102#issuecomment-3351958802),
adds retention, offline retrieval, authentication and encryption-key design to a
live relay. It is a separate extension after a concrete client prototype; the
comment's iOS/APNS claims were not verified as platform facts here.

### #198 / #131 / #152: distinct directions of proxy support

An outbound HTTP/SOCKS proxy is a **client connection choice**. A reverse proxy
terminating HTTPS/mTLS is a **server deployment choice**. Custom CA trust (#143)
validates the server certificate; presenting a client certificate (#198) is a
different direction. These must not be collapsed into a single “proxy fixed” claim.

[#143](https://github.com/Sathvik-Rao/ClipCascade/issues/143) is closed and points to
merged [#153](https://github.com/Sathvik-Rao/ClipCascade/pull/153). [#197](https://github.com/Sathvik-Rao/ClipCascade/pull/197)
remains draft/open, head `8b72190df93f04b5be40216410c0ddbf6d3a8150` at this snapshot.
Its author reports builds and a local desktop TLS-helper check, explicitly no
completed device testing. This review did not validate that CI or run the PR.

Rust has `CLIPCASCADE_COOKIE_SECURE` and an explicit WebSocket origin policy,
covered by fresh internal tests, but those are not evidence of a working
reverse-proxy/mTLS deployment. An edge requiring certificates can reject requests
before Rust sees them. Native server TLS or certificate-to-account mapping is
not required to solve that client limitation. Keep account/CSRF/revocation checks
even when an edge grants transport access.

## Duplicates and related causes

- **Client process/permissions:** #98 and the Shizuku half of #152. Permission
  setup and continued service operation are different requirements. #188 merged
  on 2026-11-01 (`58a68049b3151734f249a83cbe91a09ec343dbfb`), and the source
  contains [ShizukuPermissionsModule][android-shizuku]. No fresh device test here.
- **Client proxy:** #131 and the SOCKS5 half of #152 are the closest duplicate
  requirements. #198 is adjacent edge access, not a duplicate implementation.
- **Linux clipboard tools/focus:** #135 and #156 relate to closed #124 and #99.
  #156/#99 share the strongest startup/ownership evidence. The source still has
  the conditional at [ClipboardManager.paste][desktop-clipboard]; #171 is open,
  head `da1d816b053760e97b7ebc871fec430329d000d1`. #157 is closed **unmerged**.
  #135's [reporter update](https://github.com/Sathvik-Rao/ClipCascade/issues/135#issuecomment-4692489723)
  says the symptom disappeared without a client update. Thus one cluster, not a
  proven identical root cause on all compositors.
- **Desktop install/dependencies:** #194, #195, #196. Related installation pain,
  but missing distro package, installation workflow and Python constraint
  inconsistency require different fixes. No exact `uv` or AUR reproduction here.
- **New client surfaces:** #102, #134. Browser UI is narrower than an iOS client
  or offline REST clipboard store.
- **Login material:** #199 stands alone. It is only conditionally related to A;
  it is not evidence of a missing lockout feature or broken revoke implementation.

This mapping includes every open ID, including the issues without server relevance.

## What Rust main already supplies

These are **implemented with test evidence at the subfeature level**, not closure
claims for the issues above. Fresh execution and its limits are recorded below.

| Capability | Concrete source and test evidence | Boundary |
| --- | --- | --- |
| Account durability; live-session revoke | [auth.rs](../server/src/auth.rs), [http.rs](../server/src/http.rs), [account tests](../server/src/account_session_tests.rs); fresh `durable_credentials_survive_restart_without_rebootstrapping`, `explicit_logout_scopes_revoke_before_reply_and_preserve_other_accounts`, `fresh_login_after_logout_does_not_restore_old_cookie` | Account records survive restart; baseline HTTP sessions do not. |
| Revocation/reconnect admission | [delivery.rs](../server/src/delivery.rs): fresh `pending_upgrade_is_revoked_and_late_connect_cannot_reopen_it`, `ticket_cannot_start_after_revoke_even_when_reply_arrived_before_revoke`, `stale_generation_effect_and_ticket_cannot_target_a_replacement`; [extended wire cases](../tests/contract/test_extended.py) test stale targets and logout discovery | New admission is blocked; bytes already admitted cannot be recalled. Client reconnection is separate. |
| Framing, opaque CCB1 and receive limits | [stomp.rs](../server/src/stomp.rs), [ccb1.rs](../server/src/ccb1.rs), [legacy.rs](../server/src/legacy.rs); fresh independent split/CRLF/byte-boundary/arbitrary-input tests; extended wire `test_binary_independent_frames_split_coalesced_and_opaque`, `test_binary_receive_limit_uses_declared_content_bytes` | No assertion about OS clipboard memory, encryption-key persistence or every possible wire input. |
| Resource bounds and per-connection ordering | [delivery.rs](../server/src/delivery.rs): single writer, 64 messages/4 MiB per connection, 256/16 MiB per user, 4096/64 MiB process budgets; caps 1024 process connections/64 per user/64 subscriptions; fresh queue overflow, aggregate budget, in-flight accounting and slow-writer tests | These bound tracked transport queues, not total process RSS, lifetime Core history or all anonymous-session allocations. Ten-second whole-write timeout is not Java's progress-based timeout. |
| HTTPS-related local policy | [config.rs](../server/src/config.rs), [http_tests.rs](../server/src/http_tests.rs), [websocket.rs](../server/src/websocket.rs): fresh `router_applies_secure_cookie_and_configured_size`, `origin_policy_is_explicit_and_not_inferred_from_client_credentials` | Local policy checks are not an edge proxy, TLS or mTLS interoperability test. |
| P2P synchronous core | [p2p.rs](../server/src/p2p.rs), [existing scope document](p2p-core.md) | Present on baseline, but not wired into HTTP/WebSocket. No proof rerun or proof claim audited here. `/server-mode` is P2S; `/p2psignaling` is absent. |

Historical [P2S validation](p2s-validation.md), [desktop E2E](desktop-e2e.md),
[protocol properties](protocol-properties.md) and [integration review](parallel-integration-review.md)
remain scoped historical evidence. This review does not turn their older results
into a fresh mobile, P2P, encrypted-browser or particular-issue reproduction.

## Unmerged A/B/C snapshots

Read-only branch/worktree observations on 2026-12-09, approximately 23:36–23:42
UTC. These moving branches can change after the snapshot. They are **not** part
of the Rust baseline reviewed above, whether committed or not.

| Task | Observed identity/state | What it can add; what it does not establish |
| --- | --- | --- |
| A `codex/durable-sessions` | Initially baseline with staged/unstaged edits; by 23:42 UTC HEAD `e70b84b5c2a1de08bae3033865fae0000e4011fc` | Opt-in SQLite HTTP sessions, durable grants/restart recovery and restart tests. Committed but unmerged into the reviewed baseline; not freshly tested here. Conditional help for #199, not local-password/key recovery. |
| B `codex/lockout-core` | Initially baseline with worktree edits; by 23:39 UTC HEAD `34db1ecee11b75960748bc8ddf7f9cd85ecbcd0c` | Standalone bounded login-attempt policy. Its document explicitly says real HTTP login is **not protected** by the module. No direct open issue requires it; later auth integration is still needed. Proof claims were not audited. |
| C `codex/p2p-contract` | `65ed91dc4b86874f4196c23a57be3afa2e7b3535`, committed but unmerged into reviewed baseline | Independent P2P wire client/fixtures/Java runner and `docs/p2p-wire-contract.md`. Does **not** implement Rust signaling or WebRTC. Its Java run results are task-authored evidence, not fresh checks by this review. |

C's report identifies a zero-per-user-cap admission defect and a global-logout
upgrade race on its pinned Java runs. Treat those as explicit regression inputs
when integrating the adapter, not behavior to port. This review read that report
and its scope; it did not independently reproduce those Java findings.

## Next-task briefs, without duplicating A/B/C

Relative size is implementation/verification complexity, not an hour estimate.
Only tasks that fit the chosen release surface should gate v1.

| Priority / task | User effect and minimum scope | Acceptance and dependencies | Compatibility / size |
| --- | --- | --- | --- |
| **Investigate first — #199 login matrix** | Identify when a saved login prompts and whether A changes that exact case. One pinned desktop client and Android, encryption/key storage and client/server restart axes; record reason without secrets. | Cookie reuse with server alive; A-enabled restart reuse; memory-mode restart rejection; revoke/expiry remain rejected; missing local key/storage handled explicitly. First half independent, restart comparison waits for reviewed A. | No protocol change. **S** for controlled diagnosis, excluding any client repair; device access required. |
| **v1 — HTTPS reverse-proxy profile** (#198 adjacency) | One documented/tested edge (choose one proxy), correct HTTP→HTTPS and ws→wss behavior, origin/secure cookie settings, loopback backend and a clear trust boundary. mTLS can be an optional example after the basic profile. | Real login, CSRF, cookie flags, WS upgrade, logout closure and reconnect through edge; malicious Origin rejected; untrusted forwarding headers cannot change identity/IP policy. Re-run session restart once A lands. Missing/valid client cert only for an mTLS-capable client. | Existing HTTP/STOMP contract, no certificate-as-account shortcut. **M**: config + TLS fixtures + deployment E2E; independent of B/C until forwarded-IP integration. |
| **v1 — exact byte-size configuration** (#98 adjacency) | Add byte-level size setting/discovery, preserving safe wire cap and current queue budgets; explain original content, encrypted/base64 wire and device-local limits. | Exact boundary/one-byte-over, UTF-8, JSON and CCB1, overflow/invalid config, discovery decimal MiB, no unauthorized delivery; document queue-limited maximum payload. | Follow pinned Java `ClipCascadeProperties` byte override and discovery shape, retain named Rust safety deviations. **M**: several representations and limit interactions. Independent of A/B/C. Not an Android service fix. |
| **v1 if P2P is promised — Rust P2P network adapter** | Connect existing core to authenticated signaling, mode/STUN discovery, bounded writer, quotas, heartbeat and shared revoke lifecycle. | C's strict shared tests and defect regressions; controlled upgrade/revoke and check/write races; expiry, replacement peers, slow consumer, two real stock-client WebRTC transfers on LAN. NAT cases separately. | Uses C after review and the same authorization authority as A. **L**: asynchronous integration and E2E, not new core/proof duplication. No separate WebRTC media relay. |
| **v1 for public login — integrate B with auth** | Apply bounded login policy before expensive verification and serialize success/admission with account/session changes. Include trusted-IP source and bounded username keys. | Controlled concurrent attempts, stale success, unknown names, threshold/expiry, cleanup pressure, proxy spoofing, A's revoke/restart interactions and normal stock-client login. | After B review; coordinate auth changes with A and proxy profile. **M**: small policy adapter but delicate admission ordering. No open issue is claimed fixed; this is an existing server-plan security integration gap. |
| **After v1, or explicit browser scope — minimal browser clipboard** (#134, useful to #102) | Manual authenticated text send/receive using existing P2S; explicit client encryption choice and key handling; clear clipboard permission UX. Begin with text, add files/images only with their own acceptance. | Two-way text with unchanged stock desktop client, Unicode, limits, session expiry/revoke, reconnect and no secret leakage; real browser clipboard interaction and encrypted round trip when encryption is claimed. | Backend protocol unchanged; fits broader planned home/admin UI but does not require all admin pages first. **M**: UI + crypto interoperability + browser E2E. Independent of P2P when using P2S; benefits from A. |

Do not start another durable-session implementation, another lockout core, or
another Java P2P contract task. Review and integrate their existing work first.
The independent tracks are byte-size configuration, base HTTPS profile and browser
P2S UI; auth admission, durable sessions, lockout and P2P integration share an
authority boundary and should not be merged without combined lifecycle tests.

The optional REST/latest-clipboard proposal in #102 is **investigate first,
after v1, L if selected**: prototype a real client flow, then decide opaque-data
retention, expiry/deletion, authorization, replay and encryption ownership. Test
cross-user denial, revoked tokens, bounded storage and expired-item deletion.
It is a new protocol/product decision, not missing parity. Client-only repairs
in #98/#131/#135/#152/#156/#194–196 belong in a separately authorized client task.

## Intentional deviations and regressions to preserve

- Never revive a revoked login/connection/target generation. Existing P2S tests
  check pending upgrade and transport-admission boundaries. A future P2P adapter
  must extend the same invariant; C's reported global-logout race must not be copied.
- A valid STOMP CRLF split across WebSocket messages must buffer, not disconnect.
  Existing [split-CRLF regressions](../tests/regressions/test_protocol_partition_replay.py)
  retain strict expected behavior despite the historical Java failure. Existing
  negotiation, readiness and CCB1 regressions remain separate from parity tests.
- Do not remove wire/queue caps to mimic unrestricted transfer settings. Preserve
  bounded allocation and fail/close behavior; test byte-level discovery against
  actual accepted size. A declared content size is not proof of decrypted size.
- Do not retain expired/revoked authority merely to avoid password prompts (#199).
  Add restart/revoke permutations with A, and keep client key availability separate.
- For future P2P, a configured zero per-user cap admits no peers. C's reported
  Java first-peer exception conflicts with that invariant; require the strict
  regression on Rust. No unverified exploit claim is inferred from these issues.

## Fresh checks and limitations

No server, client or Java reference source was changed for this review.

- Fresh `CARGO_TARGET_DIR=.../target-review cargo test --workspace --locked --offline --bins`:
  **108 passed, 0 failed, 0 ignored**, 36.53 seconds test execution. This includes
  SQLite/auth/router, controlled writer interleavings, codecs and their bounded
  property checks; it does not run all library integration tests or Verus.
- Fresh `CARGO_TARGET_DIR=.../target-review .venv-review/bin/python tools/run_rust.py --suite extended`:
  **84 passed, 215 deselected, 0 skipped**, 142.76 seconds. Profile
  `p2s-memory-sessions`, 1 MiB metadata setting, local HTTP. JUnit and runner
  metadata: `reports/rust-extended-frc15tjh/`; runner exit 0, clean server exit 0,
  no forced kill. The deselections are the runner's explicit extended scope,
  not hidden failures. Binary SHA-256
  `91adf8158a8db90ef8dfcc64690e871008dc28dac4141f09e3b1a6dece9e5bae`.
- Fresh `CARGO_TARGET_DIR=.../target-review .venv-review/bin/python tools/run_rust.py --suite regressions`:
  **18 passed, 0 skipped**, 15.12 seconds. Evidence:
  `reports/rust-regressions-rn3h7zzd/`; runner exit 0, clean server exit 0,
  no forced kill. Includes two split-CRLF corpus regressions plus negotiation,
  old-STOMP-body, discovery/CCB1 boundaries and account-name corrections. This
  establishes Rust's expected behavior; Java failures remain historical evidence.
- [Preserved check manifest](evidence/upstream-issues-checks-2026-12-09.json)
  includes all **102 individual passing network test records**, runner settings,
  source/binary hashes and shutdown results. Raw JUnit/server logs remain locally
  in the ignored report directories. The 108 internal-test result is retained
  as a terminal observation, not a claimed committed raw log.
- Network metadata says `working_tree_dirty=true` because isolated build/venv
  directories and report materials were untracked. A fresh tracked diff of
  `server`, `tests`, `tools` and `reference` against the baseline was empty;
  the checked code and test selection were unchanged.
- Each network runner uses its own temporary SQLite/bootstrap credentials,
  disposable accounts and OS-selected loopback port, then shuts down its server.
  Build output and `.venv-review` were in this worktree only; no shared target/venv.
  After checks, their directories were moved to ignored `target/` and `.venv/`.
- Initial package installation could not resolve network names inside the
  sandbox; the pinned install succeeded with reviewed escalation. Initial
  loopback bind was denied before server startup; rerun used reviewed escalation.
  Those aborted attempts are not test failures or passes. Python 3.9 emits a
  LibreSSL/urllib3 warning; these checks use local HTTP, and establish no TLS claim.
- No fresh Android/iOS/Chromebook/Wayland/AUR/uv/client-keyring/mTLS check; no
  upstream issue-specific client reproduction. No current production performance,
  RSS, long-running churn or device battery claim. The backlog's resource bounds
  are explicitly narrower than a total-memory proof.
- No GitHub access truncation was observed in the inventory/comment counts.
  Attachments, external linked projects, unlinked commits and authors' CI/device
  assertions were not independently validated. Current upstream main was read,
  but its release artifacts and every PR diff were not rebuilt/audited.
- This is not a survey of all closed issues, open PRs or upstream vulnerabilities.
  Absence of a server issue in this inventory is not evidence of no server bugs.

[desktop-app]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Desktop/src/core/application.py
[desktop-config]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Desktop/src/core/config.py
[desktop-clipboard]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Desktop/src/clipboard/clipboard_manager.py
[android-app]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Mobile/src/App.js
[android-schedule]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Mobile/src/android/app/src/main/java/com/clipcascade/ScheduleService.kt
[android-shizuku]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Mobile/src/android/app/src/main/java/com/clipcascade/ShizukuPermissionsModule.kt
[java-sessions]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Server/ClipCascade_Backend/src/main/java/com/acme/clipcascade/config/SessionPersistenceConfiguration.java
[java-index]: https://github.com/Sathvik-Rao/ClipCascade/blob/2f027d88b2a6b4f77d2b100840072df17343d3d8/ClipCascade_Server/ClipCascade_Backend/src/main/resources/static/index.html
