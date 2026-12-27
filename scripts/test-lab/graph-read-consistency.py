"""Loopback protocol experiment, not a Netcatty adapter or a live Graph test."""
import json
import threading
import unittest
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer

PATH = '/v1.0/me/drive/special/approot:/vault.json'
ITEM = '/v1.0/me/drive/items/'
COPY = ITEM + 'parent:/vault-unique-copy.json:/createUploadSession'
OLD = {'id': 'A', 'eTag': '"a1"', 'cTag': '"c1"'}
NEW = {'id': 'A', 'eTag': '"a2"', 'cTag': '"c2"'}
OTHER = {'id': 'B', 'eTag': '"b1"', 'cTag': '"b-content"'}


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, body=b'', **headers):
        self.send_response(status)
        for name, value in headers.items():
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        state = self.server.state
        state.reads.append(self.path)
        if self.server is state.cdn and self.path == '/download':
            state.cdn_auth = self.headers.get('Authorization')
            if state.case == 'edit':
                state.item = state.path = NEW
            elif state.case == 'metadata':
                state.item = state.path = dict(OLD, eTag='"a2"')
            elif state.case == 'replace':
                state.item, state.path = None, OTHER
            elif state.case == 'rebind':
                # The original ID still resolves, but no longer owns this path.
                state.path = OTHER
            data = b'stale' if state.case == 'stale-cdn' else b'snapshot'
            return self.reply(200, data, ETag='"cdn-only"')
        if self.path == ITEM + 'A/content':
            return self.reply(302, Location=state.download)
        if self.path == PATH:
            meta = state.path
            if state.case == 'late' and state.reads.count(PATH) == 2:
                # Change after the last response has been selected.
                state.item = state.path = NEW
        elif self.path == ITEM + 'A':
            meta = state.item
        else:
            return self.reply(400)
        self.reply(200, json.dumps(meta).encode()) if meta else self.reply(404)

    def do_POST(self):
        state = self.server.state
        state.writes.append(self.path)
        item = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['item']
        if self.path != COPY or item.get('@microsoft.graph.conflictBehavior') != 'fail':
            return self.reply(400)
        if state.case == 'collision':
            state.copy = b'peer'
        self.reply(200, json.dumps({'uploadUrl': state.upload}).encode())

    def do_PUT(self):
        state = self.server.state
        state.writes.append(self.path)
        data = self.rfile.read(int(self.headers['Content-Length']))
        if self.server is not state.cdn or self.path != '/session' or 'Authorization' in self.headers:
            return self.reply(400)
        if state.copy is not None:
            return self.reply(409, b'{"error":{"code":"nameAlreadyExists"}}')
        state.copy = data
        self.reply(201, b'{"id":"copy"}')


def request(server, path, method='GET', body=None, headers=None):
    conn = HTTPConnection(*server.server_address, timeout=3)
    try:
        conn.request(method, path, body, headers or {})
        response = conn.getresponse()
        return response.status, response.headers, response.read()
    finally:
        conn.close()


class GraphRead(unittest.TestCase):
    def start_server(self):
        server = HTTPServer(('127.0.0.1', 0), Fixture)
        server.state = self
        thread = threading.Thread(target=server.serve_forever, args=(0.01,))
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        return server

    def setUp(self):
        self.graph, self.cdn = self.start_server(), self.start_server()
        base = 'http://127.0.0.1:%d' % self.cdn.server_port
        self.download, self.upload = base + '/download', base + '/session'
        self.item = self.path = OLD
        self.reads, self.writes, self.copy = [], [], None

    def metadata(self, path):
        status, _, data = request(self.graph, path)
        if status == 404:
            return None
        self.assertEqual(status, 200)
        return json.loads(data)

    def test_read(self):
        for case, expected_id, expected_both in [
            ('unchanged', True, True), ('edit', False, False),
            ('metadata', False, False), ('replace', False, False),
            ('rebind', True, False), ('late', True, True), ('stale-cdn', True, True),
        ]:
            with self.subTest(case=case):
                self.case, self.item, self.path, self.reads = case, OLD, OLD, []
                before = self.metadata(PATH)
                item = ITEM + before['id']
                status, headers, _ = request(self.graph, item + '/content', headers={'Authorization': 'Bearer synthetic'})
                self.assertEqual((status, headers['Location']), (302, self.download))
                status, _, data = request(self.cdn, '/download')
                self.assertEqual(status, 200)
                self.assertIsNone(self.cdn_auth)
                by_id = self.metadata(item)
                by_path = self.metadata(PATH)
                self.assertEqual(self.reads, [PATH, item + '/content', '/download', item, PATH])
                self.assertEqual(before == by_id, expected_id)
                self.assertEqual(before == by_id == by_path, expected_both)
                self.assertEqual(data, b'stale' if case == 'stale-cdn' else b'snapshot')
                if case == 'late':
                    self.assertNotEqual(self.path, by_path)
                self.assertEqual(self.writes, [])
                print(case, 'ID match:', before == by_id, 'both:', before == by_id == by_path,
                      'final:', self.path['eTag'], 'bytes:', data, 'writes: 0')

    def test_copy_only(self):
        for case in ['new', 'collision']:
            self.case, self.writes, self.copy = case, [], None
            body = json.dumps({'item': {'@microsoft.graph.conflictBehavior': 'fail'}})
            status, _, response = request(self.graph, COPY, 'POST', body, {'Content-Type': 'application/json'})
            self.assertEqual(status, 200)
            self.assertEqual(json.loads(response)['uploadUrl'], self.upload)
            status, _, _ = request(self.cdn, '/session', 'PUT', b'local', {'Content-Range': 'bytes 0-4/5'})
            self.assertEqual(self.writes, [COPY, '/session'])
            self.assertEqual((self.item, self.path), (OLD, OLD))
            self.assertEqual((status, self.copy), (201, b'local') if case == 'new' else (409, b'peer'))
            print(case, 'copy:', status, self.copy, 'original untouched')


if __name__ == '__main__':
    unittest.main()
