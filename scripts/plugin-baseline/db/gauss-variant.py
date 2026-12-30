"""Loopback MySQL error handshake only. No GaussDB server or credentials."""
import json
import os
import socket
import socketserver
import subprocess
import threading
import tempfile


MARKERS = [b'variant-test-denied', b'variant-open-denied', b'reopen-denied', b'restore-denied']


class Peer(socketserver.BaseRequestHandler):
    def handle(self):
        # MySQL clients wait for the greeting. A PostgreSQL startup packet
        # here is a protocol selection failure, even if the UI reports denial.
        self.request.settimeout(0.3)
        try:
            data = self.request.recv(1)
        except socket.timeout:
            data = None
        self.server.starts.append(data)
        if data is not None or len(self.server.starts) > len(MARKERS):
            return
        marker = MARKERS[len(self.server.starts) - 1]
        payload = b'\xff\x15\x04#28000' + marker
        self.request.sendall(len(payload).to_bytes(3, 'little') + b'\x00' + payload)


def run():
    with socketserver.TCPServer(('127.0.0.1', 0), Peer) as server:
        server.starts = []
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            config = dict(engine='gaussdb', variant='gaussdb-mysql', host='127.0.0.1',
                          port=server.server_address[1], password='')
            result = subprocess.run([
                os.environ['NETCATTY_TEST_BINARY'], '--exact', '--ignored', '--nocapture',
                '--test-threads=1', 'shell::plugin_settings_tests::source_live::original_workbench',
            ], input=json.dumps(config), text=True, stdout=subprocess.PIPE, timeout=100)
            print(result.stdout)
            result.check_returncode()
            assert 'test result: ok. 1 passed;' in result.stdout
            assert server.starts == [None, None], server.starts
            with tempfile.TemporaryDirectory() as root:
                for phase in ('import', 'export', 'restore'):
                    output = subprocess.run([
                        os.environ['NETCATTY_TEST_BINARY'], '--exact', '--ignored', '--nocapture',
                        '--test-threads=1',
                        'shell::plugin_settings_tests::source_live::cold_drafts::connections::gauss_connection_transfer',
                    ], text=True, stdout=subprocess.PIPE, timeout=80, env={
                        **os.environ, 'NETCATTY_TRANSFER_ROOT': root, 'NETCATTY_TRANSFER_PHASE': phase,
                        'NETCATTY_GAUSS_PORT': str(server.server_address[1]),
                    })
                    print(output.stdout)
                    output.check_returncode()
                    assert 'test result: ok. 1 passed;' in output.stdout
            assert server.starts == [None] * len(MARKERS), server.starts
        finally:
            server.shutdown()
            worker.join()


if __name__ == '__main__':
    run()
