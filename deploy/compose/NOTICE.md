# Deployment attribution

The base-plus-overlay layout, Caddy reverse-proxy configuration and existing-proxy
options adapt ClipCascade by Sathvik Rao Poladi, licensed under GNU GPL version 3,
at source commit `2f027d88b2a6b4f77d2b100840072df17343d3d8`:

- `README.md`, Docker self-hosting section.
- `ClipCascade_Server/docker-compose/docker-compose.yml`.
- `ClipCascade_Server/reverse-proxy/README.md`, `compose.yml`,
  `compose.caddy.yml`, `compose.existing-proxy.yml`, `compose.host-proxy.yml`
  and `caddy/Caddyfile`.

Source: <https://github.com/Sathvik-Rao/ClipCascade/tree/2f027d88b2a6b4f77d2b100840072df17343d3d8>.
The complete upstream license is retained in [LICENSE](LICENSE).
Rust-specific changes (2026 Rust ClipCascade contributors): private-file bootstrap,
SQLite storage, non-root server, explicit image selection, health and build overlays,
Rust configuration names, secure-cookie/origin policy and deployment verification.
No upstream Java runtime configuration or default password is used.
