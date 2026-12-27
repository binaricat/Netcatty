#!/usr/bin/env python3
"""Minimal localhost-only HTTP echo server for SSH port-forwarding verification."""
import http.server
import json
import socketserver
import time


class EchoHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        payload = {
            "service": "netcatty-gpui-test-host",
            "ok": True,
            "method": "GET",
            "path": self.path,
            "host_header": self.headers.get("Host", ""),
            "timestamp": int(time.time()),
        }
        body = (json.dumps(payload, indent=2) + "\n").encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass


if __name__ == "__main__":
    socketserver.TCPServer.allow_reuse_address = True
    with socketserver.TCPServer(("127.0.0.1", 8080), EchoHandler) as httpd:
        httpd.serve_forever()
