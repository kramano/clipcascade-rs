"""Validate Compose or smoke a disposable Docker deployment (never public ACME).

Run from a checkout with requirements-test.txt installed. Resources use a random
project name; cleanup only removes resources created by this invocation.
"""

import argparse
from contextlib import ExitStack, closing
import json
import os
from pathlib import Path
import platform
import secrets
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
COMPOSE = ROOT / "deploy/compose"
sys.path.insert(0, str(ROOT))


def run(*args, env=None, timeout=180):
    result = subprocess.run(
        args,
        cwd=ROOT,
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
    )
    if result.returncode:
        # Commands and output never contain the password or live HTTP headers.
        raise RuntimeError(
            f"{args[0]} failed ({result.returncode}): {result.stderr[-4000:]}"
        )
    return result.stdout.strip()


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Stack:
    def __init__(self, name, overlay, env, extra=None):
        self.env = env
        self.ready = None
        self.command = [
            "docker",
            "compose",
            "--env-file",
            os.devnull,
            "-p",
            name,
            "-f",
            str(COMPOSE / "compose.yml"),
            "-f",
            str(COMPOSE / f"compose.{overlay}.yml"),
        ]
        if extra:
            self.command += ["-f", str(extra)]

    def call(self, *args, **kwargs):
        output = run(*self.command, *args, env=self.env, **kwargs)
        if self.ready and args[0] in ('up', 'start', 'restart'):
            self.ready()
        return output

    def container(self):
        return self.call("ps", "-a", "-q", "clipcascade")

    def stop(self):
        container = self.container()
        self.call("stop", "clipcascade", timeout=70)
        state = json.loads(run("docker", "inspect", container))[0]["State"]
        assert state["ExitCode"] == 0 and not state["OOMKilled"], state

    def up(self):
        self.call("up", "-d", "--wait", "--wait-timeout", "90", timeout=180)


def config_checks(env, report):
    for overlay in ("local", "caddy", "existing-proxy", "host-proxy"):
        for build in (False, True):
            for durable in (False, True):
                configured = dict(env, SESSION_PERSISTENCE=str(durable).lower())
                stack = Stack(
                    "cc-config-check",
                    overlay,
                    configured,
                    COMPOSE / "compose.build.yml" if build else None,
                )
                doc = json.loads(stack.call("config", "--format", "json"))
                service = doc["services"]["clipcascade"]
                assert service["environment"]["CLIPCASCADE_BIND"] == "0.0.0.0:8080"
                assert (
                    service["environment"]["CLIPCASCADE_DATABASE_URL"]
                    == "sqlite:///data/clipcascade.sqlite"
                )
                ports = service.get("ports", [])
                if overlay in ("caddy", "existing-proxy"):
                    assert not ports, "Proxy backend must not be published"
                else:
                    assert len(ports) == 1 and ports[0]["host_ip"] == "127.0.0.1"
                assert (
                    service["environment"]["CLIPCASCADE_COOKIE_SECURE"]
                    == str(overlay != "local").lower()
                )
                assert (
                    service["environment"]["CLIPCASCADE_SESSION_PERSISTENCE_ENABLED"]
                    == str(durable).lower()
                )
                assert "*" not in service["environment"]["CLIPCASCADE_ALLOWED_ORIGINS"]
                trust = service["environment"]["CLIPCASCADE_TRUSTED_PROXIES"]
                if overlay == "local":
                    assert trust == ""
                elif overlay == "caddy":
                    edge = doc["services"]["caddy"]["networks"]["backend"]
                    backend = service["networks"]["backend"]
                    assert trust == edge["ipv4_address"]
                    for family in ("ipv4_address", "ipv6_address"):
                        assert backend[family] != edge[family], "Proxy and backend addresses must be distinct"
                else:
                    assert trust == env["TRUSTED_PROXY_IPS"]
                report.append(f"config: {overlay}, build={build}, durable={durable}")


def client(url, ca=None):
    from tests.support.client import HttpClient

    http = HttpClient(url)
    if ca:
        http.session.verify = str(ca)
    return http


def fresh_login(http, password):
    # Lifecycle assertions inspect the old cookie first. Reauthentication then uses
    # a fresh browser jar, including after the suite's global revocation redirect.
    http.session.cookies.clear()
    http.csrf = None
    http.login("admin", password)


def delivery(http, password, ca=None):
    """Use the unchanged independent native-protocol client, in both directions."""
    from tests.support.client import StompClient

    with ExitStack() as close:
        peer = client(http.base_url, ca)
        close.callback(peer.close)
        peer.login("admin", password)
        sockets = []
        for login in (http, peer):
            ws = StompClient(
                login,
                {
                    "x-clipcascade-recipient-updates": "1",
                    "x-clipcascade-no-self-echo": "true",
                },
            )
            close.callback(ws.close)
            ws.subscribe()
            sockets.append(ws)
        for sender, receiver in (sockets, sockets[::-1]):
            payload = "compose-" + secrets.token_hex(12) + "-☃"
            sender.send_json({"payload": payload})
            assert json.loads(receiver.message().body)["payload"] == payload


def tls_ready(url, ca):
    import requests

    session = requests.Session()
    session.trust_env = False
    try:
        deadline = time.monotonic() + 45
        while True:
            try:
                response = session.get(url + "/health", verify=str(ca), timeout=3)
                if response.status_code == 200 and response.text == "OK":
                    break
            except requests.RequestException:
                pass
            if time.monotonic() > deadline:
                raise TimeoutError("Trusted TLS health check did not become ready")
            time.sleep(0.25)
        try:
            session.get(url + "/health", timeout=3)
        except requests.exceptions.SSLError:
            return
        raise AssertionError("Test CA unexpectedly trusted without the explicit bundle")
    finally:
        session.close()


def check_runtime(stack):
    container = stack.container()
    info = json.loads(run("docker", "inspect", container))[0]
    assert info["State"]["Health"]["Status"] == "healthy"
    stack.call('exec', '-T', 'clipcascade', 'sh', '-ec',
               'for tool in cargo rustc java python3; do '
               'if command -v "$tool" >/dev/null; then exit 1; fi; done; test ! -e /src; '
               'test -s /usr/share/doc/clipcascade-rs/LICENSE; '
               'test -s /usr/share/doc/clipcascade-rs/js-sha3.LICENSE')
    assert stack.call("exec", "-T", "clipcascade", "cat", "/proc/1/comm") == "clipcascade-rs"
    status = stack.call("exec", "-T", "clipcascade", "cat", "/proc/1/status")
    assert "Uid:\t10001\t10001\t10001\t10001" in status
    assert "Gid:\t10001\t10001\t10001\t10001" in status
    for capability_set in ("CapEff", "CapPrm", "CapInh", "CapAmb"):
        assert capability_set + ":\t0000000000000000" in status
    assert "NoNewPrivs:\t1" in status
    assert info["HostConfig"]["ReadonlyRootfs"]
    for path in ('/data', '/data/clipcascade.sqlite'):
        permissions = stack.call('exec', '-T', 'clipcascade', 'stat', '-c', '%u:%g:%a', path)
        assert permissions == ('10001:10001:700' if path == '/data' else '10001:10001:600'), permissions
    stack.call('exec', '-T', '--user', '10001:10001', 'clipcascade', 'sh', '-ec',
               'test -w /data/clipcascade.sqlite; test -r /run/clipcascade/bootstrap-password')
    sidecars = stack.call('exec', '-T', 'clipcascade', 'sh', '-ec',
                          'stat -c "%u:%g:%a" /data/clipcascade.sqlite*')
    assert sidecars and all(mode == '10001:10001:600' for mode in sidecars.splitlines())
    directory_mode = stack.call('exec', '-T', 'clipcascade', 'stat', '-c', '%u:%g:%a', '/run/clipcascade')
    assert directory_mode == '10001:10001:700'
    mode = stack.call(
        "exec",
        "-T",
        "clipcascade",
        "stat",
        "-c",
        "%u:%g:%a",
        "/run/clipcascade/bootstrap-password",
    )
    assert mode == "10001:10001:600", mode
    stack.call(
        "exec",
        "-T",
        "clipcascade",
        "cmp",
        "/run/secrets/bootstrap_password",
        "/run/clipcascade/bootstrap-password",
    )
    return info


def backup_restore(stack, temp, image, http, password, username, ca, p2p=False):
    info = json.loads(run("docker", "inspect", stack.container()))[0]
    volume = next(m["Name"] for m in info["Mounts"] if m["Destination"] == "/data")
    stack.stop()
    # Copy the whole stopped directory, including any WAL/SHM sidecars.
    archive = temp / "backup"
    archive.mkdir()
    run("docker", "cp", stack.container() + ":/data/.", str(archive))
    import sqlite3

    with closing(sqlite3.connect(archive / "clipcascade.sqlite")) as database:
        assert database.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    # Restore into a NEW volume; never erase the original for this test.
    restored = volume + "-restore"
    run("docker", "volume", "create", restored)
    helper = restored + "-helper"
    original_command = list(stack.command)
    helper_created = restore_attached = False
    try:
        run(
            "docker",
            "create",
            "--name",
            helper,
            "--entrypoint",
            "sh",
            "-v",
            restored + ":/data",
            image,
            "-c",
            "chown -R 10001:10001 /data",
        )
        helper_created = True
        run("docker", "cp", str(archive) + "/.", helper + ":/data")
        run("docker", "start", "-a", helper)
        override = temp / "restore.json"
        override.write_text(
            json.dumps({"volumes": {"data": {"external": True, "name": restored}}})
        )
        stack.command += ["-f", str(override)]
        restore_attached = True
        stack.call("up", "-d", "--force-recreate", "--wait", "--wait-timeout", "90")
        fresh_login(http, password)
        assert http.request("GET", "/whoami").status_code == 200
        with closing(client(http.base_url, ca)) as restored_user:
            restored_user.login(username, password)
        transfer(http, password, ca, p2p)
        stack.stop()
    finally:
        try:
            if restore_attached:
                stack.call("rm", "--stop", "--force", "clipcascade")
        finally:
            stack.command = original_command
            try:
                if helper_created:
                    run("docker", "rm", "-f", helper)
            finally:
                run("docker", "volume", "rm", restored)


def transfer(http, password, ca, p2p):
    if not p2p:
        return delivery(http, password, ca)
    from tests.support.p2p_client import Peer, joined, signal
    with ExitStack() as close:
        other = client(http.base_url, ca)
        close.callback(other.close)
        other.login('admin', password)
        def connect(login):
            peer = Peer(login, origin=http.base_url)
            close.callback(peer.close)
            return peer
        first = joined(connect, http)
        second = joined(connect, other, [first])
        signal(first, second)
        signal(second, first)


def p2p_lifecycle(http, password, username, ca, idle):
    from tests.support.p2p_client import Peer, joined, signal
    import websocket
    with ExitStack() as close:
        anonymous = client(http.base_url, ca)
        close.callback(anonymous.close)
        try:
            peer = Peer(anonymous, origin=http.base_url)
        except websocket.WebSocketBadStatusException as error:
            assert error.status_code in (302, 401, 403)
        else:
            peer.close()
            raise AssertionError('Anonymous signaling admitted')
        user = client(http.base_url, ca)
        close.callback(user.close)
        user.login(username, password)
        def connect(login):
            peer = Peer(login, origin=http.base_url)
            close.callback(peer.close)
            return peer
        first = joined(connect, http)
        foreign = joined(connect, user)
        first.send({'type': 'OFFER', 'toPeerId': foreign.id, 'fromPeerId': first.id})
        foreign.silent()
        if idle:
            # Observe three real 40s heartbeat ticks through TLS, answering pings.
            began = time.monotonic()
            while time.monotonic() - began < 125:
                for peer in (first, foreign):
                    peer.silent(1)
            assert len(first.pings) >= 3 and len(foreign.pings) >= 3
            signal(first, first, payload='idle-survivor')
        assert user.request('POST', '/logout').status_code == 302
        foreign.closed()
        signal(first, first, payload='unrelated-login-survives')


def session_expiry_revoke(stack, http, password, ca, p2p):
    # Replayed cookie must remain revoked across process recreation in both stores.
    with closing(client(http.base_url, ca)) as replay:
        cookie = http.websocket_cookie()
        assert cookie
        assert http.request('POST', '/logout').status_code == 302
        assert replay.request('GET', '/whoami', headers={'Cookie': cookie}).status_code == 302
        stack.stop()
        stack.up()
        assert replay.request('GET', '/whoami', headers={'Cookie': cookie}).status_code == 302
    stack.env['SESSION_TTL_SECONDS'] = '4'
    stack.call('up', '-d', '--force-recreate', '--wait', '--wait-timeout', '90')
    fresh_login(http, password)
    with closing(client(http.base_url, ca)) as expired:
        cookie = http.websocket_cookie()
        assert cookie
        time.sleep(5)
        # Force the old Cookie header: the client jar must not silently enforce expiry for us.
        assert expired.request('GET', '/whoami', headers={'Cookie': cookie}).status_code == 302
        stack.stop()
        stack.up()
        assert expired.request('GET', '/whoami', headers={'Cookie': cookie}).status_code == 302
    stack.env.pop('SESSION_TTL_SECONDS')
    stack.call('up', '-d', '--force-recreate', '--wait', '--wait-timeout', '90')
    fresh_login(http, password)
    transfer(http, password, ca, p2p)


def proxy_ip_checks(stack, overlay, caddy, ca, http, password, temp, report):
    from tests.support.client import digest
    from compose_ip_probe import probe
    # Give the policy a short count but a long block so elapsed build time cannot hide a bypass.
    stack.env['MAX_ATTEMPTS_PER_IP'] = '2'
    stack.env['LOCK_TIMEOUT_SECONDS'] = '600'
    stack.call('up', '-d', '--force-recreate', '--wait', '--wait-timeout', '90')
    if overlay == 'caddy':
        caddy = stack.call('ps', '-q', 'caddy')
    fresh_login(http, password)
    network_info = json.loads(run('docker', 'inspect', stack.container()))[0]['NetworkSettings']['Networks']
    network = next(name for name in network_info if name.endswith('_backend'))
    backend_ip = network_info[network]['IPAddress']
    caddy_info = json.loads(run('docker', 'inspect', caddy))[0]
    if overlay == 'existing-proxy':
        network = stack.env['PROXY_NETWORK']
        backend_ip = network_info[network]['IPAddress']
    proxy_ip = None if overlay == 'host-proxy' else caddy_info['NetworkSettings']['Networks'][network]['IPAddress']

    def account():
        username = 'ip_' + secrets.token_hex(5)
        assert http.request('POST', '/admin/register-user', json={
            'username': username, 'password': digest(password), 'role': 'USER', 'enabled': True,
        }).status_code == 200
        return username

    def attempt(valid, success, headers=()):
        return {'valid': valid, 'success': success, 'headers': headers}

    def invoke(username, attempts, *, source=10, direct=False, trusted=False, ipv6=False):
        config = {'username': username, 'password': password, 'attempts': attempts,
                  'host': backend_ip if direct else proxy_ip, 'port': 8080 if direct else 443}
        if ipv6:
            config['host'] = caddy_info['NetworkSettings']['Networks'][network]['GlobalIPv6Address']
            assert config['host']
        if overlay == 'host-proxy' and not direct:
            from urllib.parse import urlsplit
            config.update(host='127.0.0.1', port=urlsplit(http.base_url).port,
                          source=f'127.0.0.{source}', ca=str(ca))
            return probe(config)
        args = ['docker', 'run', '--rm', '-i', '--network',
                'container:' + (stack.container() if overlay == 'host-proxy' else caddy) if trusted else network]
        if not trusted:
            prefix = backend_ip.rsplit('.', 1)[0]
            args += ['--ip', f'{prefix}.{source}']
            if ipv6:
                args += ['--ip6', f'fdcc:{241 if overlay == "caddy" else 242}::{source}']
        args += ['-v', str(ROOT / 'tools/compose_ip_probe.py') + ':/probe.py:ro']
        if not direct:
            args += ['-v', str(ca) + ':/ca.pem:ro']
            config['ca'] = '/ca.pem'
        if trusted and overlay == 'host-proxy':
            # Host NAT's gateway source is reproduced from a host connection below.
            config.update(host='127.0.0.1', port=int(stack.env['HTTP_PORT']))
            return probe(config)
        args += ['python:3.13-slim', 'python', '/probe.py']
        helper = 'cc-probe-' + secrets.token_hex(6)
        args[2:2] = ['--name', helper]
        try:
            result = subprocess.run(args, input=json.dumps(config), text=True, capture_output=True, timeout=90)
            assert result.returncode == 0, 'IP probe failed: ' + result.stderr[-1500:]
        finally:
            subprocess.run(['docker', 'rm', '-f', helper], capture_output=True, timeout=30)

    # Two actual source IPs at each edge: blocking A must not block B for the same account.
    username = account()
    invoke(username, [attempt(False, False), attempt(False, False)])
    spoof = [('X-Forwarded-For', '2001:db8::8'), ('X-Forwarded-For', '192.0.2.8'),
             ('Forwarded', 'for=192.0.2.9'), ('X-Forwarded-Proto', 'http')]
    invoke(username, [attempt(True, False, spoof)])
    invoke(username, [attempt(True, True)], source=11)
    if overlay != 'host-proxy':
        username = account()
        invoke(username, [attempt(False, False), attempt(False, False), attempt(True, False, spoof)], ipv6=True)
        invoke(username, [attempt(True, True)], source=11, ipv6=True)
        report.append(f'proxy IP: {overlay}; two real IPv6 client sources')
    # Untrusted direct peers cannot choose their own lockout identity.
    username = account()
    invoke(username, [attempt(False, False), attempt(False, False), attempt(True, False, spoof)], direct=True)
    invoke(username, [attempt(True, True)], direct=True, source=11)
    # Trusted immediate peer: malformed/duplicate chains fail closed; valid IPv6 works.
    username = account()
    for headers in ([('X-Forwarded-For', 'bad, 2001:db8::1')],
                    [('X-Forwarded-For', '2001:db8::1'), ('X-Forwarded-For', '2001:db8::2')]):
        invoke(username, [attempt(True, False, headers)], direct=True, trusted=True)
    invoke(username, [attempt(True, True, [('X-Forwarded-For', '2001:db8::1')])], direct=True, trusted=True)
    username = account()
    # Stop peeling at the rightmost untrusted hop; changing the leftmost address cannot bypass it.
    invoke(username, [attempt(False, False, [('X-Forwarded-For', '192.0.2.1, 2001:db8::5')])]*2,
           direct=True, trusted=True)
    invoke(username, [attempt(True, False, [('X-Forwarded-For', '192.0.2.2, 2001:db8::5')])], direct=True, trusted=True)
    invoke(username, [attempt(True, True, [('X-Forwarded-For', '2001:db8::6')])], direct=True, trusted=True)
    report.append(f'proxy IP: {overlay}; two real sources, untrusted direct peer, spoof/duplicate/malformed headers, IPv6 and chain boundary')
    stack.env.pop('MAX_ATTEMPTS_PER_IP')
    stack.env.pop('LOCK_TIMEOUT_SECONDS')
    stack.call('up', '-d', '--force-recreate', '--wait', '--wait-timeout', '90')
    fresh_login(http, password)


def proxy_headers(stack, overlay, caddy, caddyfile, http, ca, report):
    info = json.loads(run('docker', 'inspect', stack.container()))[0]
    network = stack.env['PROXY_NETWORK'] if overlay == 'existing-proxy' else next(
        name for name in info['NetworkSettings']['Networks'] if name.endswith('_backend'))
    helper = 'cc-headers-' + secrets.token_hex(6)
    original = caddyfile.read_text()
    if overlay == 'caddy':
        caddy = stack.call('ps', '-q', 'caddy')
    args = ['docker', 'run', '-d', '--name', helper, '--network',
            'host' if overlay == 'host-proxy' else network,
            '-v', str(ROOT / 'tools/compose_header_probe.py') + ':/probe.py:ro',
            'python:3.13-slim', 'python', '/probe.py']
    capture_port = port() if overlay == 'host-proxy' else 8090
    try:
        run(*args, str(capture_port), "127.0.0.1" if overlay == "host-proxy" else "0.0.0.0")
        capture = json.loads(run('docker', 'inspect', helper))[0]
        capture_ip = '127.0.0.1' if overlay == 'host-proxy' else capture['NetworkSettings']['Networks'][network]['IPAddress']
        upstream = f"127.0.0.1:{stack.env['HTTP_PORT']}" if overlay == 'host-proxy' else 'clipcascade:8080'
        caddyfile.write_text(original.replace(upstream, f'{capture_ip}:{capture_port}'))
        run('docker', 'restart', caddy)
        tls_ready(http.base_url, ca)
        # Anonymous capture request avoids copying any authenticated cookies to the helper.
        with closing(client(http.base_url, ca)) as request:
            response = request.request('GET', '/headers', headers={
                'Origin': http.base_url, 'X-Forwarded-For': '203.0.113.99',
                'Forwarded': 'for=203.0.113.99;proto=http', 'X-Forwarded-Host': 'evil.invalid',
                'X-Forwarded-Proto': 'http', 'X-Forwarded-Prefix': '/evil', 'X-Forwarded-Port': '1',
            })
        assert response.status_code == 200
        observed = response.json()
        assert observed['host'] == observed['x-forwarded-host'] == http.base_url.removeprefix('https://')
        assert observed['origin'] == http.base_url and observed['x-forwarded-proto'] == 'https'
        assert observed['x-forwarded-for'] != '203.0.113.99'
        assert not {'forwarded', 'x-forwarded-prefix', 'x-forwarded-port'} & observed.keys()
        report.append(f'proxy headers: {overlay}; actual Host/Origin/HTTPS scheme and edge sanitization')
    finally:
        caddyfile.write_text(original)
        try:
            run('docker', 'restart', caddy)
            tls_ready(http.base_url, ca)
        finally:
            subprocess.run(['docker', 'rm', '-f', helper], capture_output=True, timeout=30)


def smoke(overlay, durable, image, base_env, temp, report, p2p=False):
    import websocket
    from tests.support.client import digest

    name = "cc-smoke-" + secrets.token_hex(6)
    env = dict(
        base_env, HTTP_PORT=str(port()), SESSION_PERSISTENCE=str(durable).lower(),
        P2P_ENABLED=str(p2p).lower()
    )
    env["PROXY_NETWORK"] = name + "-proxy"
    env["TRUSTED_PROXY_IPS"] = "172.30.242.2"
    secure = overlay != "local"
    tls_port = port()
    url = (
        f"https://localhost:{tls_port}"
        if secure
        else f"http://127.0.0.1:{env['HTTP_PORT']}"
    )
    secret = temp / "password"
    secret.write_text(secrets.token_urlsafe(32))
    secret.chmod(0o600)
    env["BOOTSTRAP_PASSWORD_FILE"] = str(secret)
    env["PUBLIC_ORIGIN"] = url
    env["DOMAIN"] = "localhost"
    extra = temp / "test.yml"
    caddyfile = temp / "Caddyfile"
    caddy = name + "-edge"
    ca = temp / "ca.pem" if secure else None
    extra.write_text("services:\n  clipcascade:\n    healthcheck:\n      interval: 1s\n      start_interval: 1s\n")
    if secure:
        # Same upstream/header policy as production; only issuer/listener differs.
        config = (COMPOSE / "caddy/Caddyfile").read_text()
        address = (
            f"https://localhost:{tls_port}"
            if overlay == "host-proxy"
            else "https://localhost"
        )
        config = config.replace("{$DOMAIN} {", address + " {\n    tls internal")
        if overlay == "host-proxy":
            config = config.replace("clipcascade:8080", f"127.0.0.1:{env['HTTP_PORT']}")
            config = config.replace(
                "    tls internal", "    tls internal\n    bind 127.0.0.1"
            )
        caddyfile.write_text(
            "{\n    admin off\n    auto_https disable_redirects\n    skip_install_trust\n}\n"
            + config
        )
        extra.write_text(
            "services:\n  clipcascade:\n    healthcheck:\n      interval: 1s\n      start_interval: 1s\n    environment:\n"
            f"      CLIPCASCADE_ALLOWED_ORIGINS: {url}\n"
        )
        if overlay == "host-proxy":
            with extra.open("a") as stream:
                stream.write("networks:\n  backend:\n    ipam:\n      config:\n"
                             "        - subnet: 172.30.243.0/24\n")
        if overlay == "existing-proxy":
            with extra.open("a") as stream:
                stream.write("    networks:\n      proxy:\n"
                             "        ipv4_address: 172.30.242.3\n"
                             "        ipv6_address: fdcc:242::3\n")
        if overlay == "caddy":
            with extra.open("a") as stream:
                stream.write(
                    "  caddy:\n    ports: !override\n"
                    f"      - '127.0.0.1:{tls_port}:443'\n    volumes:\n"
                    f"      - '{caddyfile}:/etc/caddy/Caddyfile:ro'\n"
                )
    stack = Stack(name, overlay, env, extra)
    ca_env = os.environ.get("WEBSOCKET_CLIENT_CA_BUNDLE")
    network_created = proxy_created = False
    try:
        if overlay == "existing-proxy":
            run("docker", "network", "create", "--subnet", "172.30.242.0/24", "--ipv6", "--subnet", "fdcc:242::/64", env["PROXY_NETWORK"])
            network_created = True
        stack.up()
        if overlay == "host-proxy":
            info = json.loads(run("docker", "inspect", stack.container()))[0]
            gateway = next(iter(info["NetworkSettings"]["Networks"].values()))["Gateway"]
            env["TRUSTED_PROXY_IPS"] = gateway
            stack.call("up", "-d", "--force-recreate", "--wait", "--wait-timeout", "90")
        info = check_runtime(stack)
        if overlay in ("caddy", "existing-proxy"):
            assert all(
                not bindings for bindings in info["NetworkSettings"]["Ports"].values()
            )
        if secure:
            if overlay == "caddy":
                caddy = stack.call("ps", "-q", "caddy")
            else:
                network = (
                    ["--network", "host"]
                    if overlay == "host-proxy"
                    else [
                        "--network",
                        env["PROXY_NETWORK"],
                        "--ip", "172.30.242.2", "--ip6", "fdcc:242::2",
                        "-p",
                        f"127.0.0.1:{tls_port}:443",
                    ]
                )
                run(
                    "docker",
                    "run",
                    "-d",
                    "--name",
                    caddy,
                    *network,
                    "-v",
                    str(caddyfile) + ":/etc/caddy/Caddyfile:ro",
                    env["CADDY_IMAGE"],
                )
                proxy_created = True
            edge = json.loads(run("docker", "inspect", caddy))[0]
            report.append({"proxy": overlay, "image_id": edge["Image"],
                           "version": run("docker", "exec", caddy, "caddy", "version")})
            deadline = time.monotonic() + 45
            while True:
                try:
                    run(
                        "docker",
                        "cp",
                        caddy + ":/data/caddy/pki/authorities/local/root.crt",
                        str(ca),
                    )
                    break
                except RuntimeError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(0.25)
            tls_ready(url, ca)
            os.environ["WEBSOCKET_CLIENT_CA_BUNDLE"] = str(ca)
            stack.ready = lambda: tls_ready(url, ca)
        password = Path(env["BOOTSTRAP_PASSWORD_FILE"]).read_text()
        with ExitStack() as close:
            http = client(url, ca)
            close.callback(http.close)
            fresh_login(http, password)
            assert http.request("GET", "/validate-session").text == "OK"
            assert http.request("GET", "/server-mode").json() == {"mode": "P2P" if p2p else "P2S"}
            cookies = list(http.session.cookies)
            assert cookies and all(
                c.secure == secure and c.has_nonstandard_attr("HttpOnly")
                for c in cookies
            )
            username = "compose_" + secrets.token_hex(5)
            assert (
                http.request(
                    "POST",
                    "/admin/register-user",
                    json={
                        "username": username,
                        "password": digest(password),
                        "role": "USER",
                        "enabled": True,
                    },
                ).status_code
                == 200
            )
            transfer(http, password, ca, p2p)
            if overlay == "local" and not durable and not p2p:
                from runner_support import verify_test_report

                junit = ROOT / "reports" / f"{name}-contract.xml"
                test_env = dict(os.environ, CC_TEST_ADMIN_PASSWORD_FILE=env["BOOTSTRAP_PASSWORD_FILE"])
                test_env.pop("CC_TEST_ADMIN_PASSWORD", None)
                test_env.pop("PYTEST_ADDOPTS", None)
                run(
                    sys.executable,
                    "-m",
                    "pytest",
                    "tests/contract",
                    "tests/regressions",
                    "-m",
                    "not properties and not replay",
                    "--base-url",
                    url,
                    "--profile",
                    "p2s-memory-sessions",
                    "--tb=short",
                    "--junitxml",
                    str(junit),
                    env=test_env,
                    timeout=1200,
                )
                report.append({"independent_contract": verify_test_report(junit)})
                # Global logout contract cases may revoke this separate smoke login.
                fresh_login(http, password)
            try:
                bad = websocket.create_connection(
                    url.replace("https:", "wss:").replace("http:", "ws:")
                    + ("/p2psignaling" if p2p else "/clipsocket"),
                    cookie=http.websocket_cookie(),
                    origin="https://wrong.invalid",
                    timeout=5,
                    http_no_proxy=["localhost", "127.0.0.1"],
                )
            except websocket.WebSocketBadStatusException as error:
                assert error.status_code == 403
            else:
                bad.close()
                raise AssertionError("Wrong Origin was accepted")
            # Restart and recreate both preserve accounts; cookie lifetime differs.
            for operation in ("restart", "recreate"):
                from tests.support.client import StompClient
                from tests.support.p2p_client import Peer, PeerClosed
                stale = Peer(http, origin=url).assigned() if p2p else StompClient(http)
                if p2p:
                    stale.listed([stale])
                stack.stop()
                try:
                    if p2p:
                        stale.text()
                    else:
                        stale.receive()
                except (PeerClosed, ConnectionError, websocket.WebSocketConnectionClosedException):
                    pass
                else:
                    raise AssertionError('Old socket remained usable across process stop')
                finally:
                    stale.close()
                if operation == "recreate":
                    # Existing DB must ignore a different bootstrap password.
                    Path(env["BOOTSTRAP_PASSWORD_FILE"]).write_text(
                        secrets.token_urlsafe(32)
                    )
                    stack.call(
                        "up", "-d", "--force-recreate", "--wait", "--wait-timeout", "90"
                    )
                else:
                    stack.up()
                assert http.request("GET", "/whoami").status_code == (
                    200 if durable else 302
                )
                fresh_login(http, password)
                if operation == "recreate":
                    with closing(client(url, ca)) as replacement:
                        replacement.login("admin", Path(env["BOOTSTRAP_PASSWORD_FILE"]).read_text(), success=False)
                user = client(url, ca)
                close.callback(user.close)
                user.login(username, password)
                if p2p:
                    with closing(Peer(http, origin=url).assigned()) as fresh:
                        fresh.listed([fresh])
                        assert fresh.id != stale.id
                transfer(http, password, ca, p2p)
            if overlay == "caddy" and not durable and not p2p:
                from tests.support.client import StompClient
                with closing(StompClient(http, {"heart-beat": "0,10000"})) as idle:
                    assert idle.connected.headers["heart-beat"] == "20000,0"
                    ticks = []
                    for _ in range(2):
                        idle.ws.settimeout(25)
                        _, body = idle.ws.recv_data()
                        assert body in (b"\n", b"\r\n")
                        ticks.append(time.monotonic())
                    assert 18 <= ticks[1] - ticks[0] <= 25
                transfer(http, password, ca, p2p)
                report.append('P2S: two real STOMP heartbeat ticks through trusted TLS')
            if secure and not durable and not p2p:
                proxy_ip_checks(stack, overlay, caddy, ca, http, password, temp, report)
                proxy_headers(stack, overlay, caddy, caddyfile, http, ca, report)
            if p2p:
                p2p_lifecycle(http, password, username, ca, idle=overlay == "caddy" and not durable)
            session_expiry_revoke(stack, http, password, ca, p2p)
            backup_restore(stack, temp, image, http, password, username, ca, p2p)
        report.append(
            f"runtime: {overlay}, durable={durable}, p2p={p2p}; TLS={secure}; login/session/bidirectional transport, "
            "Origin/cookies, UID/file mode, SIGTERM, restart/recreate/bootstrap, stopped backup/restore"
        )
    except BaseException:
        # Server diagnostics contain no credentials or clipboard bodies; retain only this
        # disposable service's startup/shutdown output when a health/runtime gate fails.
        try:
            report.append({"failed_scenario": {"overlay": overlay, "durable": durable, "p2p": p2p},
                           "server_log": stack.call("logs", "--no-color", "--tail", "40", "clipcascade")})
        except Exception:
            report.append({"failed_scenario": overlay, "diagnostics_unavailable": True})
        raise
    finally:
        if ca_env is None:
            os.environ.pop("WEBSOCKET_CLIENT_CA_BUNDLE", None)
        else:
            os.environ["WEBSOCKET_CLIENT_CA_BUNDLE"] = ca_env
        # The only down -v in this tool targets its random, disposable project.
        try:
            stack.call("down", "-v", "--remove-orphans", timeout=100)
        finally:
            try:
                if proxy_created:
                    run("docker", "rm", "-f", "-v", caddy)
            finally:
                if network_created:
                    run("docker", "network", "rm", env["PROXY_NETWORK"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--config-only", action="store_true")
    parser.add_argument(
        "--image",
        help="Already built local image; otherwise build a unique disposable image",
    )
    parser.add_argument("--report", type=Path, default=ROOT / "reports/compose.json")
    args = parser.parse_args()
    report = {
        "source": run("git", "rev-parse", "HEAD"),
        "dirty": bool(run("git", "status", "--porcelain")),
        "host": platform.platform(),
        "checks": [],
        "status": "failed",
    }
    image = args.image or "clipcascade-rs:smoke-" + secrets.token_hex(6)
    built = False
    try:
        with tempfile.TemporaryDirectory(prefix="cc-compose-") as directory:
            temp = Path(directory)
            password_file = temp / "password"
            password_file.write_text(secrets.token_urlsafe(32))
            password_file.chmod(0o600)
            env = dict(
                os.environ,
                CLIPCASCADE_IMAGE=image,
                BOOTSTRAP_PASSWORD_FILE=str(password_file),
                DOMAIN="clipboard.example.com",
                PUBLIC_ORIGIN="https://clipboard.example.com",
                PROXY_NETWORK="existing-proxy",
                HTTP_PORT="8080",
                CADDY_IMAGE="caddy:2.11.9-alpine",
                TRUSTED_PROXY_IPS="172.30.242.2",
            )
            config_checks(env, report["checks"])
            if not args.config_only:
                report["daemon"] = json.loads(
                    run("docker", "info", "--format", "{{json .}}")
                )["Architecture"]
                if not args.image:
                    run(
                        "docker",
                        "build",
                        "--build-arg",
                        "VCS_REF=" + report["source"],
                        "-t",
                        image,
                        ".",
                        timeout=1800,
                    )
                    built = True
                info = json.loads(run("docker", "image", "inspect", image))[0]
                assert info["Config"]["Labels"]["org.opencontainers.image.revision"] == report["source"], "Image revision must match the test checkout"
                report["image"] = {
                    key: info[key] for key in ("Id", "Architecture", "Os")
                }
                for overlay in ("local", "caddy", "existing-proxy", "host-proxy"):
                    if overlay == "host-proxy" and platform.system() != "Linux":
                        report["checks"].append(
                            "NOT RUN: host-proxy runtime requires native Linux host networking"
                        )
                        continue
                    for durable in (False, True):
                        for p2p in (False, True):
                            scenario = temp / f"{overlay}-{durable}-{p2p}"
                            scenario.mkdir()
                            smoke(overlay, durable, image, env, scenario, report["checks"], p2p)
            report["status"] = "config-only passed" if args.config_only else "passed"
    finally:
        try:
            if built:
                run("docker", "image", "rm", image)
        finally:
            args.report.parent.mkdir(parents=True, exist_ok=True)
            args.report.write_text(json.dumps(report, indent=2) + "\n")
            print(json.dumps(report, indent=2))


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, lambda signum, frame: sys.exit(128 + signum))
    main()
