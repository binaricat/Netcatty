"""Offline TLS replay of the official 1.2.4 arm64 ZIP. Run from the repository root."""
import base64
import hashlib
import json
from pathlib import Path
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading


def build():
    # The shared transport has no injectable client. Compile its exact download loop
    # in a temporary example, changing only the test client's trust store.
    source = Path('crates/netcatty-transport/src/plugin_host/download.rs').read_text()
    part = source[source.index('use std::io::Write'):source.index('async fn fetch_bounded_bytes')]
    part = part.replace('use super::package;', 'use netcatty_transport::init_tls_crypto_provider as ensure_crypto_provider;')
    part = part[:part.index('fn ensure_crypto_provider()')] + part[part.index('fn build_no_redirect_client('):]
    marker = 'let builder = Client::builder()'
    assert part.count(marker) == 1
    part = part.replace(marker, marker + '''
        .tls_built_in_root_certs(false)
        .add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read("ca.pem").unwrap()).unwrap())''')
    update = Path('app/src/runtime/app_update.rs').read_text()
    verify = update[update.index('pub(crate) fn verify_package'):update.index('pub(crate) fn discard_invalid_download')]
    with tempfile.NamedTemporaryFile(dir='app/examples', prefix='https_replay_', suffix='.rs', mode='w') as example:
        example.write(Path(__file__).with_suffix('.rs').read_text())
        example.write('\n' + verify + '\n#[allow(unused_imports)] mod fixture {\n' + part + '\n}\n')
        example.flush()
        name = Path(example.name).stem
        result = subprocess.run(['cargo', 'build', '--locked', '--offline', '-j1', '-p', 'netcatty-gpui',
                                 '--example', name, '--message-format=json-render-diagnostics'],
                                stdout=subprocess.PIPE, check=True)
        binaries = [event['executable'] for event in map(json.loads, result.stdout.splitlines())
                    if event.get('executable') and event['target']['name'] == name]
        binary, = binaries
        return binary


class Replay(socketserver.StreamRequestHandler):
    def headers(self, stream):
        first = stream.readline(4096).decode('ascii').split()
        while stream.readline(4096) not in (b'\r\n', b''):
            pass
        return first[:2]

    def handle(self):
        self.connection.settimeout(15)
        method, host = self.headers(self.rfile)
        assert method == 'CONNECT' and host in ('github.com:443', 'release-assets.githubusercontent.com:443')
        self.wfile.write(b'HTTP/1.1 200 Connection established\r\n\r\n')
        try:
            tls = self.server.context.wrap_socket(self.connection, server_side=True)
        except ssl.SSLError as error:
            print('TLS handshake:', error, flush=True)
            assert 'UNKNOWN_CA' in str(error)
            self.server.seen.append('untrusted')
            return
        with tls, tls.makefile('rb') as stream:
            method, path = self.headers(stream)
            assert method == 'GET'
            case = path.split('?')[1]
            self.server.seen.append(case)
            print(host, case, flush=True)
            locations = {'foreign': 'https://unapproved.invalid/file', 'loop': 'https://github.com/a?loop',
                         'retry': 'https://release-assets.githubusercontent.com/asset?full'}
            if case in locations:
                tls.sendall(f'HTTP/1.1 302 Found\r\nLocation: {locations[case]}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n'.encode())
                return
            assert (host == 'release-assets.githubusercontent.com:443') == (case == 'full')
            size = 1048576 if case == 'size' else 159894408
            tls.sendall(f'HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n'.encode())
            with self.server.archive.open('rb') as archive:
                block = archive.read(1048576)
                if case == 'corrupt':
                    block = block[:-1] + bytes([block[-1] ^ 1])
                tls.sendall(block)
                if case not in ('short', 'size'):
                    while block := archive.read(1048576):
                        tls.sendall(block)


def replay(root, archive, binary):
    def openssl(*args):
        subprocess.run(['openssl', *args], cwd=root, check=True)

    openssl('req', '-new', '-x509', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1',
            '-nodes', '-days', '1', '-subj', '/CN=Disposable fixture', '-addext', 'basicConstraints=critical,CA:TRUE',
            '-keyout', 'ca.key', '-out', 'ca.pem')
    openssl('req', '-new', '-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes',
            '-subj', '/CN=Local replay', '-keyout', 'server.key', '-out', 'server.csr')
    (root / 'extensions').write_text('subjectAltName=DNS:github.com,DNS:release-assets.githubusercontent.com\n')
    openssl('x509', '-req', '-in', 'server.csr', '-CA', 'ca.pem', '-CAkey', 'ca.key', '-CAcreateserial',
            '-days', '1', '-extfile', 'extensions', '-out', 'server.pem')
    with socketserver.TCPServer(('127.0.0.1', 0), Replay) as server:
        server.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        server.context.load_cert_chain(root / 'server.pem', root / 'server.key')
        server.archive = archive
        server.seen = []
        worker = threading.Thread(target=server.serve_forever)
        worker.start()
        try:
            subprocess.run([binary, str(server.server_address[1])], cwd=root, timeout=180, check=True,
                           env={'HOME': str(root), 'TMPDIR': str(root), 'PATH': '/usr/bin:/bin'})
        finally:
            server.shutdown()
            worker.join()
        assert server.seen == ['untrusted', 'foreign'] + ['loop'] * 4 + ['short', 'size', 'corrupt', 'retry', 'full']


if __name__ == '__main__':
    if sys.platform != 'darwin' or not __debug__:
        sys.exit('Requires macOS and Python assertions')
    archive = Path(sys.argv[1]).resolve(strict=True)
    with archive.open('rb') as file:
        digest = hashlib.sha512()
        while chunk := file.read(1048576):
            digest.update(chunk)
    assert base64.b64encode(digest.digest()) == b'G2RMZLcXj7jHQkMBbD4GkLe1+05myMpfcZmyC/ZVOreIOf11Y2BDewoLzeJe0jHM9Kua/G1IimV/M9oLtLhUZA=='
    binary = build()
    try:
        with tempfile.TemporaryDirectory() as root:
            replay(Path(root), archive, binary)
    finally:
        Path(binary).unlink()
