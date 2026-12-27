"""Verify actual AppKit web views against a loopback HTTP server without capturing images."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import base64
import ipaddress
import socket
import socketserver
import struct
import ssl
import subprocess
import sys
import tempfile
import threading
import time


GIF = base64.b64decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==")
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")


class Pages(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path in ("/small", "/large", "/favicon.ico", "/replace"):
            data = {"/small": GIF, "/large": GIF + bytes(65537), "/favicon.ico": PNG, "/replace": PNG}[self.path]
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.end_headers()
            self.wfile.write(data)
            return
        title = {"/first": "First", "/second": "Second"}.get(self.path)
        self.send_response(200 if title else 404)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        if title:
            if self.path == "/first":
                self.wfile.write(b'<link rel="icon" href="/large"><link rel="shortcut icon" href="/small">')
            self.wfile.write(f'<title>{title}</title><a href="/first" target="_blank">Open</a>'.encode())

    def log_message(self, *args):
        pass


class LoopbackRoute(socketserver.StreamRequestHandler):
    """Serve exactly two fixture addresses. Never contact the requested host."""
    def handle(self):
        self.request.settimeout(5)
        version, count = self.rfile.read(2)
        assert version == 5 and 0 in self.rfile.read(count)
        self.wfile.write(bytes([5, 0]))
        version, command, _, kind = self.rfile.read(4)
        assert (version, command) == (5, 1)
        if kind == 1:
            host = socket.inet_ntoa(self.rfile.read(4))
        elif kind == 3:
            host = self.rfile.read(self.rfile.read(1)[0]).decode("ascii")
        elif kind == 4:
            address = ipaddress.IPv6Address(self.rfile.read(16))
            host = str(address.ipv4_mapped or address)
        else:
            return
        port, = struct.unpack("!H", self.rfile.read(2))
        if host == "127.0.0.1.netcatty-ssh.invalid":
            host = "127.0.0.1"
        if host not in ("netcatty-browser-fixture.invalid", "127.0.0.1") or port != self.server.expected_port:
            return
        self.server.seen.add(host)
        self.wfile.write(bytes([5, 0, 0, 1, 127, 0, 0, 1, 0, 0]))
        path = self.rfile.readline(8192).split()[1]
        while self.rfile.readline(8192).strip():
            pass
        body = f"<title>Routed {host}</title>".encode()
        if path == b"/favicon.ico":
            self.server.icons.append(host)
            self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: image/gif\r\nConnection: close\r\nContent-Length: " +
                             str(len(GIF)).encode() + b"\r\n\r\n" + GIF)
            return
        if path == b"/download-slow":
            self.wfile.write(b'HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename="slow.bin"\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n')
            try:
                for _ in range(128):
                    self.wfile.write(bytes(8192))
                    time.sleep(.035)
            except (BrokenPipeError, ConnectionResetError):
                pass
            return
        if path == b"/download-file" or path == b"/download-pdf":
            data = b"distinct remote download bytes"
            mime = b"application/pdf" if path.endswith(b"pdf") else b"application/octet-stream"
            disposition = b"inline" if path.endswith(b"pdf") else b"attachment"
            self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: " + mime +
                             b"\r\nContent-Disposition: " + disposition + b'; filename="report.pdf"\r\n' +
                             b"Content-Length: " + str(len(data)).encode() + b"\r\nConnection: close\r\n\r\n" + data)
            return
        if path == b"/check-assets":
            self.server.icons_before_asset_page = list(self.server.icons)
            body = (f'<title>Checking</title><img src="http://127.0.0.1:{port}/asset" '
                    "onerror=\"document.title='Asset refused'\">").encode()
        self.wfile.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: " +
                         str(len(body)).encode() + b"\r\n\r\n" + body)


def check_device_certificates(binary, root):
    # Ephemeral local PKI. No system trust store, user keys or external requests.
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=root, check=True, stderr=subprocess.PIPE)

    options = ["-newkey", "rsa:2048", "-nodes"]
    for name in ["unrelated", "issuer"]:
        openssl("req", "-x509", *options, "-days", "1", "-subj", "/CN=" + name,
                "-addext", "basicConstraints=critical,CA:TRUE", "-keyout", name + ".key", "-out", name + ".pem")
    openssl("x509", "-in", "issuer.pem", "-outform", "der", "-out", "issuer.der")
    for scenario in ["self", "issued", "mismatch"]:
        host = "127.0.0.2" if scenario == "mismatch" else "127.0.0.1"
        leaf = ["-subj", "/CN=" + host, "-keyout", "device.key"]
        extensions = ["subjectAltName=IP:" + host, "extendedKeyUsage=serverAuth", "basicConstraints=critical,CA:FALSE"]
        if scenario == "self":
            openssl("req", "-x509", *options, *leaf, "-days", "1", "-out", "device.pem",
                    *[v for ext in extensions for v in ("-addext", ext)])
        else:
            (root/"extensions").write_text("\n".join(extensions))
            openssl("req", "-new", *options, *leaf, "-out", "request.csr")
            openssl("x509", "-req", "-in", "request.csr", "-CA", "issuer.pem", "-CAkey", "issuer.key",
                    "-CAcreateserial", "-days", "1", "-extfile", "extensions", "-out", "device.pem")
        with ThreadingHTTPServer(("127.0.0.1", 0), Pages) as server:
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(root/"device.pem", root/"device.key")
            server.socket = ctx.wrap_socket(server.socket, server_side=True)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            anchor = root/("device.pem" if scenario == "self" else "issuer.der")
            subprocess.run([binary, f"https://127.0.0.1:{server.server_port}/first", "--certificate",
                            anchor, root/"unrelated.pem", scenario], check=True, timeout=40)
            server.shutdown()


def main():
    source = Path(__file__).resolve()
    root = source.parents[2]
    with tempfile.TemporaryDirectory() as directory, ThreadingHTTPServer(("127.0.0.1", 0), Pages) as server:
        binary = Path(directory) / "owner-test"
        subprocess.run(["clang", "-fobjc-arc", "-fblocks", "-framework", "AppKit", "-framework",
                        "Foundation", "-framework", "WebKit", "-framework", "Network", "-framework", "Security",
                        "-I", str(root / "crates/netcatty-transport/src"), str(source.with_suffix(".m")),
                        "-o", str(binary)], check=True)
        if sys.argv[1:] == ["--certificate"]:
            check_device_certificates(binary, Path(directory))
            return
        threading.Thread(target=server.serve_forever, daemon=True).start()
        if sys.argv[1:] in (["--snapshot"], ["--focus"]):
            subprocess.run([binary, f"http://127.0.0.1:{server.server_port}", sys.argv[1]],
                           check=True, timeout=40)
            return
        with socket.socket() as unavailable, socketserver.ThreadingTCPServer(("127.0.0.1", 0), LoopbackRoute) as route:
            unavailable.bind(("127.0.0.1", 0))
            # This machine deliberately owns a different service at the same port.
            # A successful remote page must never touch this listener.
            unavailable.listen()
            unavailable.settimeout(0.25)
            from threading import Event
            contacted = Event()
            stop = Event()
            def local_service():
                while not stop.is_set():
                    try:
                        client, _ = unavailable.accept()
                    except (TimeoutError, OSError):
                        continue
                    contacted.set()
                    client.close()
            threading.Thread(target=local_service,daemon=True).start()
            route.expected_port = unavailable.getsockname()[1]
            route.daemon_threads = True
            route.seen = set()
            route.icons = []
            threading.Thread(target=route.serve_forever, daemon=True).start()
            subprocess.run([binary, f"http://127.0.0.1:{server.server_port}", str(route.server_address[1]),
                            str(route.expected_port), directory], check=True, timeout=90)
            stop.set()
            assert not contacted.is_set(), "remote browser reached the workstation service"
            # One request per host, only after clearing its custom origin rule.
            assert sorted(route.icons_before_asset_page) == sorted(route.seen), route.icons_before_asset_page
            assert route.seen == {"netcatty-browser-fixture.invalid", "127.0.0.1"}, route.seen


if __name__ == "__main__":
    main()
