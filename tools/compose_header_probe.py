"""Disposable capture upstream: never log requests, cookies, or credentials."""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
import sys


class Capture(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b'OK' if self.path == '/health' else json.dumps({
            key.lower(): value for key, value in self.headers.items()
            if key.lower() not in ('cookie', 'authorization')
        }).encode()
        self.send_response(200)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


if __name__ == '__main__':
    HTTPServer((sys.argv[2], int(sys.argv[1])), Capture).serve_forever()
