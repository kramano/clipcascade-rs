"""Stdlib-only HTTP probe; private credentials arrive on stdin, never argv/logs."""
import hashlib
import http.client
import json
from http.cookies import SimpleCookie
import re
import socket
import ssl
import sys
from urllib.parse import urlencode


def probe(config):
    cookies = SimpleCookie()

    def request(method, path, fields=None, headers=()):
        source = (config['source'], 0) if config.get('source') else None
        sock = socket.create_connection((config['host'], config['port']), 5, source)
        if config.get('ca'):
            sock = ssl.create_default_context(cafile=config['ca']).wrap_socket(sock, server_hostname='localhost')
        conn = http.client.HTTPConnection('localhost', timeout=5)
        conn.sock = sock
        body = urlencode(fields).encode() if fields else b''
        try:
            conn.putrequest(method, path)
            if cookies:
                conn.putheader('Cookie', '; '.join(f'{key}={value.value}' for key, value in cookies.items()))
            for key, value in headers:
                conn.putheader(key, value)
            if fields:
                conn.putheader('Content-Type', 'application/x-www-form-urlencoded')
                conn.putheader('Content-Length', str(len(body)))
            conn.endheaders(body)
            response = conn.getresponse()
            for key, value in response.getheaders():
                if key.lower() == 'set-cookie':
                    cookies.load(value)
            return response.status, response.getheader('Location'), response.read().decode()
        finally:
            conn.close()

    results = []
    for attempt in config['attempts']:
        status, _, page = request('GET', '/login')
        assert status == 200
        token = re.search(r'name="_csrf"[^>]*value="([^"]+)"', page)
        assert token, 'Missing CSRF token'
        password = config['password'] if attempt['valid'] else 'deliberately-wrong'
        status, location, _ = request('POST', '/login', {
            'username': config['username'], 'password': hashlib.sha3_512(password.encode()).hexdigest(),
            '_csrf': token.group(1),
        }, attempt.get('headers', []))
        assert status == 302, f'Unexpected login status {status}'
        success = location == '/'
        assert success == attempt['success'], 'Client IP lockout decision differs from independent expectation'
        results.append(success)
    return results


if __name__ == '__main__':
    print(json.dumps(probe(json.load(sys.stdin))))
