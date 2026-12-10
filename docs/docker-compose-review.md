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
