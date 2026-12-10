# Docker Compose integration review

## Identities and scope

Input: `e76817517e9faf37a2a2c8bb9400012cfc2ac7ef` on
`codex/docker-compose-deployment`, based on `c125bd0`.
Integration base: `1f026b29cc5ecb036f9c70db458c8733ff0a2903`.
Review checkout: isolated `codex/docker-compose-review`; Java source, submodule
and release pins are unchanged. The input's native macOS evidence remains in
`deploy/compose/evidence/2026-12-09.json`; it is not Docker runtime evidence.

## Corrections and gates

- Wire current P2P, session TTL and HTTP lockout settings into Compose. Keep no
  trusted proxies in local mode; trust only bundled Caddy's fixed IP. Require
  operator-selected exact immediate peer addresses for existing/host proxies.
  Bundled Caddy has a dual-stack bridge to avoid IPv6-to-IPv4 userland-proxy
  forwarding at an IPv4-only container edge; public-host NAT still needs its own
  source-address validation.
- Native final-image tests cover four access overlays, memory/durable stores,
  P2S/P2P, bootstrap non-overwrite, UID/GID/capabilities, private tmpfs copy,
  SQLite permissions, clean SIGTERM, fresh sockets, expiry/revoke, account
  persistence and stopped backup/restore into a different volume.
- Use trusted local Caddy CA validation, reject the same server without that CA,
  check Secure/HttpOnly cookies and wrong Origin, capture actual edge headers,
  and observe real STOMP and P2P heartbeat ticks through TLS.
- Probe two actual IPv4 source addresses through each proxy and untrusted direct
  peers. Container proxy probes also use two actual IPv6 source addresses.
  Trusted direct probes cover IPv6 XFF identities, malformed/duplicate metadata
  and right-to-left chain boundaries; spoofed metadata cannot bypass blocking.
- CI selects the exact branch/PR source SHA, runs full Check as a reusable gate,
  and builds/runs native amd64 and arm64 final images. Upload/download actions
  are SHA-pinned. Publication validates tag against crate version and consumes
  checksum/ID/architecture/revision/version-checked tested archives without rebuild.
- PR, main and review-branch CI never publish. No release tag is created and
  no publishing dispatch is part of this delivery.

## Execution evidence

The first native run at `677059910c34cd3abb6f21dc9ebdd27d4d0a025f`
([Container](https://github.com/kramano/clipcascade-rs/actions/runs/48459712457))
built and started both architectures; each passed 304 independent HTTP/STOMP
contract/regression cases with no failures/errors/skips. The subsequent runner
reauthentication failed because the old cookie still needed the expected
`/login?expired` transition after global revocation. The runner now observes
lifecycle assertions first, then uses a fresh cookie jar for reauthentication.
This failed run is retained; it is not a complete runtime pass.

Expiry replay now sends the frozen Cookie header explicitly, and the recreated
bootstrap file is independently rejected as a replacement password. The contract
runner reads its test credential from a private file, including admin restoration.
Artifact actions moved to SHA-pinned Node 24 versions after the first run warned
that the original Node 20 actions were deprecated.

Run `618a51da0e2a21b3d5d3988b9a8378a0acd79d74`
([Container](https://github.com/kramano/clipcascade-rs/actions/runs/48460937857))
passed all four local P2S/P2P memory/durable scenarios on arm64 before finding a
Caddy startup collision: Docker dynamically allocated the proxy's intended `.2`
address to the backend first. Both services now receive distinct explicit IPv4
and IPv6 addresses. The existing-proxy fixture likewise reserves its synthetic
backend address before starting the separately managed edge.

The full [Check run on 6770599](https://github.com/kramano/clipcascade-rs/actions/runs/48459712490)
completed successfully: Rust, Rust P2P, Java profiles, protocol/proofs and mutation
gates. This is intermediate-source evidence; final integration still requires
both workflows on the delivery SHA.

Run `cea0fe6ccd5f4f05693340626011aae7194939a0`
([Container](https://github.com/kramano/clipcascade-rs/actions/runs/48462564963))
started Caddy and passed trusted TLS/WSS delivery before the new heartbeat probe
used a 15-second read deadline against the server's advertised `20000,0` contract.
The probe now asserts that advertisement, waits at most 25 seconds per tick and
requires two distinct ticks 18–25 seconds apart. No server timing or assertion
was disabled. A one-second test-only health start interval reduces repeated
startup polling; the shipped health check retains its production intervals.

Run `6d66fb6d812388892d91867bbbbcdbafc738b8f1`
([Container](https://github.com/kramano/clipcascade-rs/actions/runs/48464423255))
passed all local, Caddy and existing-proxy mode/store combinations on arm64,
including real IPv4/IPv6 source separation, spoof/chain rejection, captured
Host/Origin/scheme, STOMP heartbeat and P2P idle survival. The host-proxy fixture
then failed to attach a static-IP test client to an automatically allocated
Docker network. The disposable host-proxy test network now declares its subnet;
the production host overlay remains unchanged. This is a fixture allocation fix,
not a relaxation of the untrusted-peer assertion.

Hosted execution is in progress. This section is updated only from completed
runs; workflow definitions and static parsing alone are not runtime evidence.
Local daemon is unavailable; no runtime was installed and no Docker context was
changed. The standalone probe regression passed using a real loopback HTTP
listener, including duplicate-header preservation and a deliberately wrong
expected decision that must fail. Actionlint, shell syntax and Compose parsing
also passed locally.

## Remaining boundaries

Public Let's Encrypt issuance/renewal needs an operator-owned domain, DNS and
ports; only a trusted local CA is used by the gate. P2P results establish
signaling, not WebRTC/NAT payload transfer. Desktop/mobile deployment E2E,
rootless/SELinux variants and production load are separate work. Recreate and
restore use the same schema/image; no downgrade compatibility is claimed.
Host NAT trust applies to all local processes able to use that upstream and
requires deployment-specific source-address validation. No crates.io or GHCR
publication or full Java feature parity is claimed.
