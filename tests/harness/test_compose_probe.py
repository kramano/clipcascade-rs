"""Ensure the standalone deployment probe fails on a wrong security decision."""
from http.server import BaseHTTPRequestHandler, HTTPServer
from threading import Thread

import pytest

from tools.compose_ip_probe import probe


def test_probe_preserves_duplicate_headers_and_rejects_wrong_decision():
    seen = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'<input name="_csrf" value="test-token">')

        def do_POST(self):
            seen.append(self.headers.get_all('X-Forwarded-For'))
            self.rfile.read(int(self.headers['Content-Length']))
            self.send_response(302)
            self.send_header('Location', '/login?error')
            self.end_headers()

        def log_message(self, *args):
            pass

    with HTTPServer(('127.0.0.1', 0), Handler) as server:
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        config = dict(host='127.0.0.1', port=server.server_port, username='fixture', password='fixture',
                      attempts=[dict(valid=True, success=False, headers=[
                          ('X-Forwarded-For', '192.0.2.1'), ('X-Forwarded-For', '2001:db8::1')])])
        try:
            assert probe(config) == [False]
            assert seen == [['192.0.2.1', '2001:db8::1']]
            config['attempts'][0]['success'] = True
            with pytest.raises(AssertionError, match='lockout decision'):
                probe(config)
        finally:
            server.shutdown()
            worker.join(timeout=5)
            assert not worker.is_alive()


def test_contract_credentials_file_preserves_exact_password(tmp_path, monkeypatch):
    from tests.support.fixtures import admin_password
    password = tmp_path / 'password'
    password.write_text('exact password with newline\n')
    password.chmod(0o600)
    monkeypatch.setenv('CC_TEST_ADMIN_PASSWORD_FILE', str(password))
    monkeypatch.delenv('CC_TEST_ADMIN_PASSWORD', raising=False)
    assert admin_password() == 'exact password with newline\n'
