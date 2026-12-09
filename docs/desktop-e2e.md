# Full macOS desktop client ↔ Rust ↔ independent peers

2026-12-08, America/Argentina/Buenos_Aires. **Core data paths were checked both ways
with the real app, network, AES-GCM and system clipboard.** Logout, connection loss,
fresh login after restart and password-change revocation were also exercised.
This was desktop↔test-peer, not desktop↔desktop or a fully automated GUI test.

## Identity and topology

- Rust: clean main 685597d271ad70b225326c7e9c4db1f3badc5476; server code unchanged,
  work branch codex/desktop-e2e. Locked debug build succeeded, binary SHA-256
  e18232f3365a14a195938cf4838f95a8d1f0b725063a2f8b9b439f5ca09560d5.
- macOS 15.3/24D2059, arm64.
- Official [v3.5.1 ARM ZIP](https://github.com/Sathvik-Rao/ClipCascade/releases/download/v3.5.1/ClipCascade-Apple_macOS.ARM_M-Series.zip),
  49,165,720 bytes; SHA-256 95793cb9b9b29216b66b83d37d7ad4e82c74aa487b4d5a94f7349e0f4dea087a
  matched the [release API digest](https://api.github.com/repos/Sathvik-Rao/ClipCascade/releases/tags/v3.5.1).
- Contents/MacOS/ClipCascade SHA-256 eda3ea3badbc8f1075f5b2bb5c06d507a1bff4bbd360ae12622105da6b487d1a;
  Mach-O arm64, ad-hoc signature, bundle ID ClipCascade. [Notes](https://github.com/Sathvik-Rao/ClipCascade/releases/tag/v3.5.1)
  call macOS version 3.5.0, while Info.plist says 0.0.0. Binary/source equivalence
  was not established.
- Java source 2f027d88b2a6b4f77d2b100840072df17343d3d8 unchanged; the full desktop
  application was not run against Java in this check.

One side was the unchanged official executable with its own login/crypto/tray/
clipboard monitor/transport. Independent network peers used tests/support/client.py
and [desktop_peer.py](../tools/desktop_peer.py) for AES-GCM/synthetic fixtures, without
importing desktop modules or replacing application components.

## Isolation and control

`.venv/bin/python tools/run_rust.py --interactive` preserves existing suites/cleanup,
uses loopback/private temporary SQLite/bootstrap, and prints the path to a0600
connection.json, not its password. Enter/EOF stops; restart keeps DB but discards
memory sessions. Confirm health after restart before continuing.

Observed URL 127.0.0.1:62443, p2s-memory-sessions, 1 MiB, synthetic desktop_e2e user.
No password/cookie is in the report. Desktop subprocess used a separate process
group and disposable profile as working directory and child home, without changing
persistent environment. DATA was under profile/Library/Application Support/ClipCascade:
encryption enabled, 664937 PBKDF2-HMAC-SHA256 iterations, empty extra salt, receive
on, no local size cap, server 1 MiB. Keyring/raw-password saving off. Send initially
off; after synthetic clipboard confirmation the app was relaunched with send=true
in its private profile, using its own saved authenticated session. Downloads stayed
in profile/Downloads; notifications off. Absence of background update requests is
not claimed; no public clipboard server login was used.

CUA detected ClipCascade but its window/menu API timed out. The user confirmed the
window and performed login, Preview copy and Download File. CUA controlled TextEdit,
Finder and an already-open Preview. Only synthetic fixtures/test documents were used;
private clipboard contents were neither extracted nor saved.

## Observed results

| Action | Observation | Result |
| --- | --- | --- |
| Wrong/correct password |User confirmed attempts; log had two failures then Login successful:200|PASS|
| Full client connection |Websocket connected; discovery/updates showed separate binary-capable desktop|PASS|
| Receive CCB1 text |User confirmed ASCII marker; CUA pasted exact two-line Unicode/emoji in TextEdit|PASS|
| Receive JSON text |Exact JSON-prefixed reverse marker and Spanish second line pasted|PASS on repeat|
| Send text |Real TextEdit copy; binary peer got CCB1, legacy got JSON; valid GCM tag/exact 54 bytes|PASS|
| Send file |Real Finder copy; both peers recovered exact 285 bytes/name|PASS|
| Receive file |Encrypted CCB1, user Download File; three saved copies matched bytes/hash|PASS|
| Send image |User copied Preview pixels; both peers decrypted PNG with exact 16×16RGBA pixels|PASS|
| Receive distinct image |24×12green/magenta image; Preview New from Clipboard/save; exact pixels|PASS|
| Mixed legacy/binary |One JSON and one CCB1 event per desktop text/file/image copy|PASS|
| Peer receive limit |11 bytes reached normal peers but not limit 10peer during 1s; subsequent 10 bytes decrypted exactly|PASS|
| Duplicate/echo observations |First three copies produced exactly 6 data events; client log suppressed received-image write|PASS within finite window|
| Discovery/updates |Independent peer reflected desktop join/relaunch and limited-peer join/leave|PASS; no raw desktop trace|
| App logout |User Log out and quit; desktop cookie 200→302, app exited; peers retained 200/two ready subscriptions|PASS|
| Restart/relogin |Old cookie 302, retries; explicit app restart/user login then exact fresh CCB1 marker|PASS with manual login; automatic reauthentication unproved|
| Password revoke |HTTP 200, old cookie 302, sockets closed; fresh peer saw only itself; incoming marker did not alter clipboard, new copy absent at peer|PASS within finite window|
| Full app against Java |Not performed|NOT CHECKED|

The first JSON paste was reported empty. Repeated Unicode JSON/CCB1 succeeded through
the real clipboard; no reproducible server/crypto/client data defect was established
and no cause is assigned to that first attempt. Initial report 50d7ded stopped too
early at GUI tooling; user assistance and other accessible apps enabled completion.

## Session loss and revocation

After server restart, health returnedOK and SQLite remained while sessions vanished.
Desktop first saw connection refused, then retried about every 10–12s. Its log reported
invalid JSON(HTTP 200) for server-mode because stale-session redirects led to login HTML.
This is observed unclear client diagnostics, not an established Rust defect. Login
form appeared after explicit app restart, not verified automatic recovery. After
user login, CUA pasted `CC-E2E restored after server restart`.
[Restart log](evidence/desktop-e2e/desktop-restart.txt).

After admin password change, a fresh peer used new credentials but deliberately
kept the old AES key for the negative incoming test: illegally delivered data would
still have been decryptable by old desktop. Clipboard retained the prior marker.
Copying `CC-E2E outbound after revoke` produced no peer data event, with an additional
1s silence check. This checks new post-change messages, not recall of admitted bytes.
[Revocation log](evidence/desktop-e2e/desktop-password-revoke.txt).

## Exact synthetic data

- Text: `CC-E2E mac→peer: Привет 👋\nsegunda línea ñ`,54 UTF-8 bytes, SHA-256
  2578e530267db15faa622230f3ab4da52060f24a9595dfadf8dc462e29d862a5.
- File: `bytes(range(256)) + b'ClipCascade synthetic file\x00\xff\n'`,285 bytes,
  SHA-256 451efa44636c4997127cde802ffc5a2acc624fc5abcc9a0160bf665a8157339c.
  Received .bin, (1).bin and (2).bin matched; repeated download created copies.
- 16×16PNG fixture 671 bytes became 192 bytes after client encoding; every pixel matched.
  Image-file hash alone is not the interoperability criterion.
- Reverse RGB 24×12: left(20,220,60), right(230,20,180); received RGBA SHA-256
  438e9986b26c7b36be7a01393f1209b9fee6ddcfd9539d9f55d7d1b7a139c17b.

[Sanitized observations](evidence/desktop-e2e/observations.json); local details:
reports/desktop-e2e-20261208 and reports/rust-interactive-6lc5f9y3.
No keys/cookies/raw passwords/private documents/clipboard are included. Ciphertext
arrival alone was not counted: GCM authentication and original plaintext/pixels/files
were actually checked. Unicode fixture bytes remain untranslated intentionally.

## Reproduction

1. Download/check pinned ZIP and unpack with ditto -x -k.
2. Start interactive Rust; use private connection file solely to create a disposable account.
3. In another terminal set CC_DESKTOP_WORKDIR to a fresh directory,
   CC_DESKTOP_CONNECTION_FILE to runner file, and CC_DESKTOP_PASSWORD to disposable
   password (environment, not argument/report). Install pycryptodome==3.20.0 and
   Pillow==11.3.0 in the Python environment or WORK/peer-deps.
4. Run `.venv/bin/python -i tools/desktop_peer.py`; it prepares account/profile/fixtures
   and binary peer. `connect('legacy', False)` adds legacy peer. Launch the unchanged
   full executable separately with disposable home/profile.
5. Log in with encryption enabled/send=false. `send_text()` sends encrypted JSON;
   `send_binary('text', expected['reverse'].encode())` sends CCB1. Observe clipboard
   by normal paste into a new test document.
6. Enable send only after placing synthetic clipboard data. Copy text fixture,
   Finder file and Preview pixels. Peer events record format/hashes/GCM comparisons
   and sanitized controls.
7. Send files with `send_binary('files', (fixture_dir/'cc-e2e-file.bin').read_bytes(),
   [['cc-e2e-from-peer.bin', 285]])`; use app Download File and compare bytes.
   Send a distinct PNG, create Preview from clipboard, save and compare pixels.
8. Keep desktop cookie from private DATA only in checker memory. App logout must
   give 302 without redirect-following while other peers retain 200. Relaunch/login,
   restart server, confirm health, observe retries/old-cookie denial, explicitly
   restart app and log in, then receive a unique marker.
9. Admin-update password using digest(new disposable password). Check old sockets/
   cookie revoked. Fresh peer/new password plus old AES key sends a marker that
   must not alter old desktop clipboard; new desktop copy must not reach peer
   within the documented finite window.
10. Close app/peers, stop runner, verify own processes gone and remove disposable
    profile/DB/secrets, retaining only sanitized evidence. Helper is not a GUI replacement.

## Tool checks and limits

Only runner/helper/docs changed. Contract-runner tests 55 passed; diff-check and helper
AST parsing passed. Real smoke checked helper startup/crypto/fixtures, server restart,
Enter/EOF cleanup, 0600connection file and metadata: [smoke](evidence/desktop-e2e/interactive-smoke.txt).
Final server exited 0/clean/no forced kill and private DB runtime was removed.
No old network/Rust/Verus result is presented as a fresh run; unchanged core was
not retested here. TLS, P2P, Android/other OS, crash recovery, load/production were untested.
No raw desktop trace establishes update-cache versus HTTP discovery fallback.
Two stock desktops, Java control and the complete desktop-local-limit matrix were
not run. User-assisted GUI actions mean this is not fully automated E2E.

All test-created processes stopped and port 62443 closed; temporary dependencies,
profile/cookies/settings under /tmp/cc-desktop-retry were removed, created windows
closed, personal settings unchanged. Clipboard retained a synthetic marker.
One autosaved synthetic TextEdit document, Untitled 2.rtf in its iCloud Documents,
could not be deleted because macOS denied filesystem access; OS protections were
not altered. This historical leftover is not part of repository evidence.
No merge/push occurred during this experiment.
