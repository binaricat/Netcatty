"""Run the native workbench against local InfluxQL and Flux response fixtures."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import subprocess
import sys
import threading
from urllib.parse import parse_qs, urlsplit

FLUX = 'from(bucket: "probe") |> range(start: -1h)'
INFLUXQL = 'SELECT * FROM east, west'


class Handler(BaseHTTPRequestHandler):
    def reply(self, data, kind='application/json'):
        raw = data.encode() if isinstance(data, str) else json.dumps(data, ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def do_GET(self):
        if self.path != '/ping':
            self.send_error(404)
            return
        self.send_response(204)
        self.send_header('X-Influxdb-Version', '1.8.10')
        self.end_headers()

    def do_POST(self):
        path = urlsplit(self.path).path
        body = self.rfile.read(int(self.headers['Content-Length'])).decode()
        if path == '/api/v2/query' and body == FLUX:
            self.server.queries.append(FLUX)
            self.reply('#datatype,string,long,string,long\r\n'
                       ',result,table,site,reading\r\n'
                       ',,0,east,701\r\n\r\n'
                       '#datatype,string,long,long,string,string\r\n'
                       ',result,table,reading,site,station\r\n'
                       ',,1,802,north,北站\r\n', 'text/csv')
            return
        query = parse_qs(body).get('q', [''])[0]
        if path != '/query':
            self.send_error(404)
            return
        if query == INFLUXQL:
            self.server.queries.append(query)
            series = [dict(name='east', columns=['time', 'reading'], values=[['2026-01-01T00:00:00Z', 301]]),
                      dict(name='west', columns=['reading', 'time', 'station'],
                           values=[[502, '2026-01-02T00:00:00Z', '西站']])]
        elif query == 'SHOW DATABASES':
            series = [dict(name='databases', columns=['name'], values=[['probe']])]
        elif query.startswith('SHOW MEASUREMENTS'):
            series = []
        else:
            self.server.errors.append(query)
            self.send_error(400)
            return
        self.reply({'results': [{'series': series}]})


def run(mode):
    if mode not in ('original', 'repaired'):
        raise ValueError(mode)
    with ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
        server.queries, server.errors = [], []
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        config = dict(engine='influxdb', host='127.0.0.1', port=server.server_port,
                      password='', database='probe', influxColumns=mode == 'repaired')
        try:
            result = subprocess.run([os.environ['NETCATTY_TEST_BINARY'], '--ignored', '--exact',
                                     '--nocapture', '--test-threads=1',
                                     'shell::plugin_settings_tests::source_live::original_workbench'],
                                    input=json.dumps(config), text=True, timeout=90)
        finally:
            server.shutdown()
            worker.join()
        if server.errors or server.queries != [INFLUXQL, FLUX]:
            raise RuntimeError((server.errors, server.queries))
        result.check_returncode()


if __name__ == '__main__':
    run(sys.argv[1])
