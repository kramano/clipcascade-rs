# Account session controls (stage 1)

Profile: `p2s-memory-sessions`. Source pin:
`2f027d88b2a6b4f77d2b100840072df17343d3d8`; independently pinned release JAR:
`v3.5.1`, SHA-256 `9281b487ff0af218e59674a1d81def9794232000e16de12c3b050fc8abecf8a5`.

## Explicit logout routes

- `DELETE /logout-session`: revoke every login of the caller.
- `DELETE /admin/logout-user-session`, JSON `username`: revoke every login of
  that account. The singular spelling does not select an individual session.
- `DELETE /admin/logout-all-sessions`: revoke every account, including the caller.
- Existing `POST /logout` still revokes only the current login.

The owner rechecks authorization and executes existing account/network revocation
before replying. Cookies, connected sockets and sockets awaiting CONNECT lose
access. New authentication remains possible. No Core/proof bodies changed.

Admin logout denial is `403 Forbidden`; malformed/unknown usernames are `400`.
Success bodies match SessionService. In memory mode a principal can remain after
revocation until its HTTP session observes expiration; repeated logout then still
reports that principal. After HTTP invalidation or ordinary logout, the last
principal disappears and the response reports no active sessions. This is response
bookkeeping only; Core validity is the authorization boundary.

The new scenarios live in `tests/contract/test_account_session_controls.py` and
use the same HTTP/WebSocket client for Java and Rust. They cover permissions,
CSRF, all login scopes, unrelated users, caller revocation, repeated requests,
empty/unknown users, pre-CONNECT sockets and fresh login. A controlled auth test
checks that the response cannot precede revocation and that stale actors cannot
revoke again. Existing P2S suites remain part of the validation gate.

### First slice validation (2026-12-09)

The focused module passed **26/26 on Java and Rust**, no skips:
`reports/java-5yhm5c6f/java.xml`, `reports/rust-all-2wxtnfbg/rust.xml`.
Both disposable servers shut down cleanly. The temporary
`/private/tmp/account-session-focus.py` wrapper changed only pytest selection in
existing runners (`--suite all`); report counts describe the focused module, not
the full suite. The initial full runs exposed test-only probe/redirect mistakes;
those runs are not passing evidence. Full-suite validation is recorded below.

The baseline workspace unit run passed 125 tests; the subsequently added
`explicit_logout_scopes_revoke_before_reply_and_preserve_other_accounts` test also
passed. `cargo clippy --workspace --all-targets --locked -- -D warnings` passed.
