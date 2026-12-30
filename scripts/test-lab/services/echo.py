#!/usr/bin/env python3
"""Loopback HTTP echo inside the lab target: answers with the host and a marker."""
import http.server
import json
import os

HOST = os.environ.get("LAB_TARGET", "netcatty-target")


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = (json.dumps({"service": "netcatty-services-echo", "host": HOST, "path": self.path}) + "\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    http.server.ThreadingHTTPServer(("0.0.0.0", int(os.environ.get("LAB_ECHO_PORT", "22225"))), Handler).serve_forever()
