# Docker Compose deployment

Docker Compose is the primary installation path. The Rust image/workflow in this
change is **prepared, not published**: build locally until a release has actually
published `ghcr.io/kramano/clipcascade-rs`. Do not assume that an example version
tag already exists. This guide is for one server and one SQLite database, on
Linux amd64 or arm64. Container execution on both architectures is a release
gate, not a result established by the workflow definition.

The deployment follows the pinned Java project's base-plus-proxy-overlay layout;
see [attribution and retained GPL license](../deploy/compose/NOTICE.md). All
configuration below is for the actual Rust implementation. No Java `CC_*` flags,
H2 directories or shared default password apply.

## Start locally

Prerequisites: Docker Engine/Desktop already running, Docker Compose **2.24.4+**,
Git, and Python 3 for the one-time password-file example. Docker builds Rust;
you do not need a host Rust compiler. The runtime image contains no Java,
Python or Verus verifier. From a clone of this repository:

```sh
cd deploy/compose
export COMPOSE_PROJECT_NAME=clipcascade
export COMPOSE_FILE=compose.yml:compose.local.yml:compose.build.yml
export CLIPCASCADE_IMAGE=clipcascade-rs:local
export VCS_REF="$(git rev-parse HEAD)"
```

Create the private bootstrap file once. This prompts without shell history,
refuses to overwrite a file, writes UTF-8 bytes without a trailing newline, and
uses mode 0600 in a private directory:

```sh
python3 - <<'PY'
import getpass, os
os.makedirs('secrets', mode=0o700, exist_ok=True)
os.chmod('secrets', 0o700)
password = getpass.getpass('Initial admin password: ')
assert password and len(password.encode('utf-8')) <= 4096
assert password == getpass.getpass('Repeat password: ')
fd = os.open('secrets/admin-password', os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
with os.fdopen(fd, 'wb') as output:
    output.write(password.encode('utf-8'))
PY
docker compose config --quiet
docker compose build --pull clipcascade
docker compose up -d --wait
docker compose ps
```

Open `http://localhost:8080` and sign in as `admin` with that password. Native
clients on this computer use the same base URL (without `/login`). Other machines
cannot reach this loopback-only listener; use HTTPS below for remote clients.
`HTTP_PORT` changes the host port. Inside Docker, the server must bind to
`0.0.0.0:8080`; binding the container to `127.0.0.1` would break proxy access.

Keep the same project name and files for subsequent operations. `COMPOSE_FILE`
above is a POSIX environment variable; alternatively repeat the corresponding
`-f compose.yml -f compose.local.yml -f compose.build.yml` flags every time.
Select exactly one access overlay: local, Caddy, existing-container proxy, or
host proxy. Do not combine them: Compose merges port lists. When changing an
existing installation to a different overlay, first run `docker compose down`
with its old `COMPOSE_FILE` (without `-v`). Then select the new files and start
again. This preserves data/certificate volumes while replacing the old network
configuration and proxy service.

### Password and storage permissions

The file is mounted read-only as `/run/secrets/bootstrap_password`. Docker Compose
file secrets are bind mounts; their `uid/gid/mode` fields do not remap ownership.
The short root entrypoint copies the file to tmpfs at
`/run/clipcascade/bootstrap-password` with owner `10001:10001`, mode 0600, in a
0700 directory, then `exec`s the server through `gosu` as UID/GID 10001. Rust is
PID 1; SIGTERM goes directly to its existing graceful shutdown handler. The
Compose grace period is 45 seconds. The root entrypoint needs only the explicitly
listed capabilities; the running server has no effective capabilities.

There is no password in image layers, environment values, command arguments, or
committed `.env`. Only the file **path** is an environment value. The source file
remains on the host: protect it and its backups. `BOOTSTRAP_PASSWORD_FILE` can
select another path (use an absolute path outside this checkout if preferred).
The runtime copy disappears with the container's tmpfs. This makes ordinary
Linux file ownership and Docker Desktop file sharing usable without requiring a
host user with UID 10001. Rootless/user-namespace/SELinux deployments still need
their own mount-access validation; do not solve errors with world-readable files.

Bootstrap creates `admin` only when the **user table is empty**. Changing this
file during an update does **not** reset an existing password. Change passwords
through the authenticated application. Keep a valid nonempty file mounted even
after bootstrap: the current Rust configuration reads/validates a configured file
on every startup, before deciding whether the database needs bootstrap.

The project-scoped named volume `data` stores `/data/clipcascade.sqlite` and any
SQLite sidecars. The entrypoint initializes the volume root's ownership; it does
not recursively rewrite existing database files. Restore files with owner 10001.
Never run two instances against the same database, and never use `down -v` for
an installation you want to keep. A normal `down` keeps named volumes.

Sessions default to memory: accounts survive restart, but clients must log in
again. To preserve login sessions, set `SESSION_PERSISTENCE=true` before `up -d`.
Switching back to `false` clears persisted sessions; switching on again does not
revive them. See [durable sessions](durable-sessions.md).

## A dedicated domain with Caddy

Use this when ports 80/443 are free. Set correct A/AAAA DNS records to this host,
allow/forward TCP 80 and 443, and ensure outbound access to the certificate
authority. Incorrect IPv6 records can break issuance. Use a dedicated hostname,
not a URL path or a hostname with a port:

```sh
# Same directory, project name, password file and CLIPCASCADE_IMAGE as above.
docker compose down # Old access overlay; keeps named volumes.
export DOMAIN=clipboard.example.com
export COMPOSE_FILE=compose.yml:compose.caddy.yml
docker compose config --quiet
docker compose up -d --wait
docker compose logs --tail=100 caddy clipcascade
```

Replace the example domain. Clients use `https://clipboard.example.com`.
Only Caddy publishes ports; the backend port is not published. Caddy persists
certificates/account state in `caddy_data` and configuration in `caddy_config`.
Keep both volumes. Caddy obtains and renews certificates and redirects HTTP to
HTTPS automatically when DNS/challenges work. **Public ACME issuance/renewal was
not exercised during this change.** Local CA testing is a different check.

The overlay sets `CLIPCASCADE_COOKIE_SECURE=true` and an exact HTTPS WebSocket
Origin. Caddy preserves Host and Origin, handles WebSocket upgrades, and rebuilds
X-Forwarded-For/Host/Proto at the edge; it strips Forwarded, X-Forwarded-Port and
X-Forwarded-Prefix. Its HTTP upstream is intentional. Rust currently uses relative
login redirects and explicit cookie/origin settings; it does not need a fictional
Java-style forwarding switch. The Caddy image defaults to `2.11.9-alpine`; set
`CADDY_IMAGE` to a reviewed version/digest when updating it.

## Use an existing reverse proxy

Do not start the bundled Caddy if another proxy already owns 80/443. Keep the same
application hostname for login, APIs and WebSockets; native clients cannot complete
external browser-only SSO or CAPTCHA challenges. Keep ClipCascade authentication.

For an existing **container proxy**, select its existing Docker network:

```sh
export PUBLIC_ORIGIN=https://clipboard.example.com
export PROXY_NETWORK=my-existing-proxy-network
export TRUSTED_PROXY_IPS=172.20.0.2 # Replace with the controlled proxy container IP
export COMPOSE_FILE=compose.yml:compose.existing-proxy.yml
docker compose config --quiet
docker compose up -d --wait
```

Route the whole hostname to `http://clipcascade:8080` on that network. The backend
has no published port. Only trusted containers should join the shared proxy
network; avoid another service with the same `clipcascade` DNS alias there.
Keep the proxy's current certificate/renewal setup. For an existing Caddy, the
bundled [site block](../deploy/compose/caddy/Caddyfile) supplies the header policy;
replace `{$DOMAIN}` with your hostname in its existing configuration.

For a proxy installed **directly on the Docker host**:

```sh
export PUBLIC_ORIGIN=https://clipboard.example.com
export TRUSTED_PROXY_IPS=172.20.0.1 # Replace with the measured host proxy peer IP
export COMPOSE_FILE=compose.yml:compose.host-proxy.yml
docker compose config --quiet
docker compose up -d --wait
```

Use `http://127.0.0.1:8080` as upstream (or set `HTTP_PORT`). The upstream is
loopback-only; a container's `localhost` is a different network namespace.
This option does not start a second proxy. An HTTPS origin with an explicit public
port is supported by `PUBLIC_ORIGIN` when your existing proxy handles that port.

Configure HTTP/1.1 WebSocket Upgrade/Connection forwarding for `/clipsocket` and
`/p2psignaling`,
preserve Host including the public port and Origin, and set upstream read/write
idle timeouts longer than the client's heartbeat/expected idle interval (e.g.
3600 seconds). Caddy supports upgrades automatically without a forced stream
timeout in this configuration. Pass the whole application, not just `/login`.
Secure cookies require the public URL to stay HTTPS; do not strip Origin or
disable client TLS validation to fix a handshake.

At the public edge, replace client-supplied X-Forwarded-For with the socket peer's
address, set X-Forwarded-Proto/Host from the actual connection, and remove
Forwarded/Prefix/Port unless you explicitly and safely rebuild them. A CDN/tunnel
adds a trust hop and requires a separate explicit trust configuration; these
examples assume a single HTTPS edge.

### Trusted proxy and HTTP lockout

The current server enforces login lockout before password hashing. Only exact IP
literals in `CLIPCASCADE_TRUSTED_PROXIES` can supply X-Forwarded-For. CIDRs,
hostnames and wildcards are rejected. Forwarded and X-Real-IP never select an
identity. Duplicate, malformed or oversized XFF from a trusted peer fails closed;
valid chains are read right to left until the first untrusted hop. IPv4-mapped
IPv6 is canonicalized to IPv4. See [HTTP policy](http-lockout-integration.md).

The local overlay trusts nobody. Bundled Caddy uses backend address
`172.30.241.2`, and Rust trusts only that address, not the subnet. If the default
`172.30.241.0/24` overlaps your routes, set `BACKEND_SUBNET` and
`CADDY_BACKEND_IP` and `APP_BACKEND_IP` together to an unused subnet and two
distinct fixed addresses (defaults `.2` and `.3`). Explicitly assigning both
prevents the backend's dynamic allocation from taking Caddy's address first.
Only controlled services may join this dedicated network. The Caddy bridge is
dual stack (`BACKEND_IPV6_SUBNET=fdcc:241::/64`,
`CADDY_BACKEND_IPV6=fdcc:241::2`, `APP_BACKEND_IPV6=fdcc:241::3`); change all
three together if needed. The application
still listens on IPv4, so only the Caddy IPv4 upstream address is trusted.

Do not replace this with an IPv4-only bridge while publishing IPv6: Docker can
forward host IPv6 ports to an IPv4 container through its userland proxy, obscuring
client source addresses. See [Docker port publishing](https://docs.docker.com/engine/network/port-publishing/).
Validate address preservation on the actual host, especially with Desktop or
additional NAT. Existing container proxies need equivalent dual-stack networking
when serving IPv6 clients.

Existing-container and host-proxy overlays require `TRUSTED_PROXY_IPS`, a
comma-separated list of the immediate proxy's exact source IPs as seen by Rust.
Give the existing container proxy a stable address. Do not trust its entire
Docker network, all private IPs or public client addresses. A host proxy's
connection through Docker port forwarding normally appears as the backend
bridge gateway on native Linux. Inspect that network and verify with requests;
Docker Desktop, rootless networking and other NAT arrangements may differ:

```sh
docker inspect "$(docker compose ps -q clipcascade)" \
  --format '{{json .NetworkSettings.Networks}}'
```

Set the measured gateway as `TRUSTED_PROXY_IPS` only if all processes able to
reach the host-loopback upstream are trusted. NAT can collapse multiple local
processes to that address; Rust cannot distinguish them. Use the dedicated
container proxy when that host trust boundary is unsuitable. Never expose the
host-proxy upstream beyond loopback. A CDN or additional proxy needs a separately
reviewed chain and edge sanitization policy.

Compose maps `MAX_ATTEMPTS_PER_IP` (30), `MAX_UNIQUE_IP_ATTEMPTS` (15),
`LOCK_TIMEOUT_SECONDS` (60), `LOCK_TIMEOUT_SCALING_FACTOR` (2),
`LOCKOUT_MAX_USERS` (4096), `LOCKOUT_MAX_IPS` (16384) and
`LOCKOUT_RETENTION_SECONDS` (86400) to the corresponding `CLIPCASCADE_*`
variables. All must be positive; lockout history resets on process restart even
with durable sessions. Keep defaults unless you have a concrete policy need.

## Update a pinned image

After a maintainer actually publishes a version, set `CLIPCASCADE_IMAGE` to the
released `ghcr.io/kramano/clipcascade-rs:vX.Y.Z`, or its immutable manifest digest.
Replace `vX.Y.Z` with an existing version. Drop `compose.build.yml` when pulling.
Keep the project name, volume, secret and chosen access overlay unchanged.

```sh
# Back up first, using the procedure below.
docker compose pull clipcascade
docker compose up -d --wait --no-build
docker compose ps
```

For a local build, use a new explicit local tag and `VCS_REF`, enable the build
overlay, run `docker compose build --pull clipcascade`, then `up -d --wait`.
Recreate smoke tests use the **same schema**; no arbitrary downgrade compatibility
is promised. If migrations prevent rollback, restore the pre-update backup and
its compatible image together. Read release notes before upgrading.

## Stopped backup and restore

These commands use the same project/file environment as your running installation.
Schedule the brief interruption. Protect backups: durable sessions contain login
credentials. Back up the whole stopped data directory, including possible WAL
sidecars; do not `cp` a live SQLite file.

```sh
mkdir -p backups
chmod 700 backups
docker compose stop clipcascade
umask 077
docker compose run --rm --no-deps -T --entrypoint tar clipcascade \
  -C /data -czf - . > backups/data.tar.gz
docker compose start clipcascade
```

Check the stop succeeded (exit code 0, not SIGKILL/137); allow more than the default
grace period if storage cannot drain within 45 seconds. Retain the image version,
Compose configuration and password file separately. Caddy's data/config volumes
should also be backed up while Caddy is stopped if you need to preserve its CA
account/certificates. The SQLite backup above does not include them.

Restore to a **new** project/volume first, with a compatible image and valid
bootstrap file. Stop any test instance before extraction. The following refuses
to overwrite a nonempty volume:

```sh
# Use a new project name and avoid publishing the old installation's ports.
export COMPOSE_PROJECT_NAME=clipcascade-restore
export COMPOSE_FILE=compose.yml
docker compose run --rm --no-deps -T --entrypoint sh clipcascade -ec \
  'test -z "$(ls -A /data)"; tar -C /data -xzf -; chown -R 10001:10001 /data; chmod 700 /data' \
  < backups/data.tar.gz
# Select ONE access overlay and a free local port for validation.
export HTTP_PORT=8081
export COMPOSE_FILE=compose.yml:compose.local.yml
docker compose up -d --wait
```

Verify login and actual clipboard delivery. For restoring a production HTTPS
setup, select its HTTPS overlay before serving remote clients. A restore replaces
state with the backup snapshot, including any durable sessions. Never run both
old/new application processes on the same SQLite volume.

## Logs, health and troubleshooting

```sh
docker compose ps
docker compose logs --tail=100 clipcascade
docker compose exec clipcascade curl --fail http://127.0.0.1:8080/health
docker compose exec clipcascade cat /proc/1/status
```

`/health` is a liveness endpoint, not a full database/protocol probe. Look for
UID 10001 in `/proc/1/status` (an `exec id` reports the helper's configured user,
not necessarily PID 1). Restart policy restarts an exited process; Docker does
not automatically restart a merely unhealthy process.

| Symptom | Check |
| --- | --- |
| Cannot connect to Docker daemon | Start your existing runtime; inspect `docker context show`. These tools never switch context or install a runtime. |
| Bootstrap metadata/read error | Source file exists, directory traversable to the daemon, nonempty UTF-8, <=4096 bytes, host mode 0600; verify mount permissions. |
| SQLite read-only/permission error | Volume `/data` and restored files belong to UID/GID 10001; only one server uses them. |
| Image pull fails | This change publishes nothing. Build locally or select a version actually present in GHCR. |
| Caddy 502 | Backend healthy, correct network/upstream and internal bind `0.0.0.0:8080`. |
| TLS issuance fails | DNS including AAAA, inbound 80/443, outbound access, persistent writable Caddy data; inspect Caddy logs. |
| WebSocket 403 | Exact Origin scheme/host/public port, session and proxy authorization. |
| WebSocket 302/login page | Missing/expired session cookie or external authentication middleware. |
| Disconnect after a fixed interval | Proxy idle timeout, heartbeat, session expiry or network interruption. |
| Login lost after restart | Memory sessions are the default; accounts are still stored in SQLite. |

Do not share passwords, cookie/header dumps or private database backups in reports.

## Verification and release workflow

From the repository root with `requirements-test.txt` installed:

```sh
python3 tools/check_compose.py --config-only
python3 tools/check_compose.py
# Or exercise an already built final image without rebuilding:
python3 tools/check_compose.py --image clipcascade-rs:local
```

The full runner requires a local Docker daemon; it builds a uniquely tagged image
unless `--image` is supplied. It uses random Compose project names, disposable
volumes, loopback ports and a local Caddy CA. It removes only its own resources;
it never prunes, changes context or stops other containers. Reports include source
SHA/dirty state, actual image ID/architecture and completed checks; failures exit
nonzero. Host-proxy runtime testing needs native Linux host networking and is
explicitly marked unrun on macOS. Config checks cover all four overlays with/without
build and with both session modes (16 combinations).

Full runtime checks cover unchanged independent HTTP/STOMP contract/regression
tests; bidirectional delivery through Caddy and existing proxies; Secure/HttpOnly
cookies; allowed/wrong Origin; trusted TLS and rejection without the CA; unpublished
backend ports; PID 1 UID/capabilities and bootstrap copy mode/content; clean SIGTERM;
account/session behavior across restart/recreate; bootstrap non-overwrite; stopped
backup, SQLite integrity and restore to a fresh volume followed by login/delivery.
The image recreation is a same-schema update smoke. Public ACME and physical
power-loss recovery are not covered.

[Container workflow](../.github/workflows/container.yml) runs on PRs/main and on
explicit release/manual events. It resolves one exact source SHA, builds and tests
natively on `ubuntu-24.04` (amd64) and `ubuntu-24.04-arm` (arm64), saves the tested
images as run-scoped artifacts, and makes publishing depend on both jobs. PR/test
jobs have only `contents: read`, no registry login/secrets, and no
`pull_request_target`/privileged untrusted-code handoff. Only the release/manual
publish job gets `packages: write`. Publication loads those images without a
rebuild and checks revision labels, then publishes version and full `sha-<commit>`
multiarch manifests to `ghcr.io/kramano/clipcascade-rs`; no floating `latest` tag.
Manual testing defaults to `publish=false`; an empty tag tests the selected branch.
A supplied tag must exactly match `v` plus the crate version. Publication requires
a version tag, both native image jobs and the reusable full Check workflow on the
same source SHA. Archive checksums, image IDs, architecture and revision/version
labels are checked before pushing the loaded images. PRs, main and `codex/**`
pushes run tests without publishing. No GHCR publication is part of this review.

Before the first public binary distribution, verify the tag's corresponding source
is publicly retrievable, dependency notices in `/usr/share/doc/clipcascade-rs` are
complete, and GHCR package visibility permits unauthenticated users to pull it.
The Docker build copies dependency license/copyright files and the application's
GPL/MIT notices; embedded assets and migrations require no separate runtime copy.

### Evidence on 2026-12-09

Base: `c125bd07c6eea9f64066316ed0cc29680ff4a2ef`. Work was isolated on
`codex/docker-compose-deployment`; no Java pin/source, Rust protocol code or other
review checkout was modified. Evidence identifies this base plus deployment-file
changes, not a Linux release that was never built.

| Check / command | Actual environment / result |
| --- | --- |
| `python3 tools/check_compose.py --config-only` | Docker Compose 2.40.3; all 16 combinations parsed and binding/cookie/origin/persistence assertions passed. |
| `actionlint .github/workflows/container.yml`; `sh -n deploy/compose/entrypoint.sh`; Python compilation; `git diff --check` | Passed. These are static checks, not runtime proof. |
| `cargo build --workspace --locked --offline` | Passed on macOS 15.3 arm64, Rust 1.100.0; native executable only. |
| `tools/run_rust.py --suite baseline` | **464 passed**, 13 explicitly deselected generated/replay cases, no failures/skips, native server exit 0, no forced kill; `reports/rust-baseline-u_a_f4jg/`. Python 3.9.6 emitted its existing urllib3/LibreSSL warning. |
| `tools/check_compose_native.py --caddy /private/tmp/clipcascade-compose-tools/caddy` | Caddy 2.11.9 + native Rust, macOS arm64: both session modes passed trusted TLS/rejection without CA, login/session, Secure/HttpOnly cookies, bidirectional STOMP before/after restart, bootstrap non-overwrite, SIGTERM exit 0 and SQLite integrity. A separate capture upstream verified Host/Origin/scheme and rejection of spoofed forwarded headers. Local CA never installed into system trust. |
| `tools/check_compose.py` / `docker version` | Runtime check stopped: `desktop-linux` socket `/Users/max/.docker/run/docker.sock` does not exist. No context changes or runtime installation. |
| Final Linux image / Compose startup / secret mounts / volume restore | **Not run locally**, on either architecture. CI checks prepared; results are not claimed. |
| Public certificates, renewal, actual desktop/mobile clients and WebRTC/NAT | **Not run**. |

Native fallback commands require a locally provided Caddy executable and
`cargo build --workspace --locked`. That fallback checks the production proxy
header block with a loopback upstream/local issuer; it does not substitute for
the container runner. Sanitized evidence and file hashes are retained under
`deploy/compose/evidence/`; full local reports remain under `reports/`.

## P2S/P2P selection and remaining boundaries

P2S is the default. Set `P2P_ENABLED=true` and recreate to select authenticated
`/p2psignaling`; P2S `/clipsocket` is then unavailable. `P2P_STUN_URL` controls
the advertised STUN URL. Both modes use the same accounts, login policy and
`SESSION_PERSISTENCE` toggle. `SESSION_TTL_SECONDS` sets inactivity expiry.
Clients must open fresh sockets after every restart, including durable sessions.
For custom connection caps/rates, add a Compose environment override using the
actual variables listed in the [server configuration](../server/README.md).

Current integration evidence, exact CI identities and limitations are recorded in
[Docker Compose review](docker-compose-review.md). The earlier table above is
historical evidence for the original input, not a current container result.
The runtime gate now includes both modes, both session stores and all four access
overlays; real-source-IP lockout checks through all three proxy deployments;
malformed/duplicate XFF, IPv6 chain identities and direct untrusted peers;
Host/Origin/scheme capture; P2P isolation/revoke and actual heartbeat ticks through
Caddy; session expiry/revocation replay, restart and same-schema recreation;
stopped backup/restore and non-root database reopening.

Signaling is not WebRTC/NAT data transfer. Public ACME issuance/renewal, real
cross-network WebRTC, rootless/SELinux variants, desktop/mobile deployment E2E
and production load remain separate deployment-specific checks. No crates.io
or GHCR release and no full Java feature parity is claimed.

Sources: [Docker file secret semantics](https://docs.docker.com/reference/compose-file/services/#secrets),
[Caddy proxy headers/WebSockets](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy),
[Caddy automatic HTTPS prerequisites](https://caddyserver.com/docs/automatic-https),
[official Rust images](https://hub.docker.com/_/rust),
[official Caddy images](https://hub.docker.com/_/caddy).
