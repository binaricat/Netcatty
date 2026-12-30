"""Exercise GPUI against disposable loopback protocol fixtures, never a cloud account."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import gzip
import json
import os
import sqlite3
import subprocess
from contextlib import closing
import threading
import tempfile
import time
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

SQL = 'SELECT Name FROM Account'
BQ = '/bigquery/v2/projects/project'
SF = '/services/data/v61.0'
DB = '/api/2.0/sql/statements'
SNOW = '/api/v2/statements'


D1_SQL = {
    'SELECT * FROM missing_table': 'sql-error',
    'SELECT 42 AS missing_result': 'bad-response',
    "INSERT INTO sample(id,title) VALUES (7,'写入甲') RETURNING title": 'insert',
    "UPDATE sample SET title='修改乙' WHERE id=7 RETURNING title": 'update',
    "SELECT title || '-回读' AS result FROM sample WHERE id=7": 'read',
    'DELETE FROM sample WHERE id=7 RETURNING id': 'delete',
    "SELECT '剩余' || COUNT(*) AS result FROM sample": 'count',
}
D1_METADATA = {
    'SELECT sqlite_version()',
    "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    "SELECT name, tbl_name, sql FROM sqlite_master WHERE type = 'trigger' ORDER BY name",
    "SELECT name, sql FROM sqlite_master WHERE type = 'view' ORDER BY name",
}


class Handler(BaseHTTPRequestHandler):
    def d1(self, path):
        if self.command != 'POST' or path != '/client/v4/accounts/project/d1/database/project/query':
            raise ValueError('unexpected D1 endpoint')
        sql = json.loads(self.rfile.read(int(self.headers['Content-Length'])))['sql']
        action = D1_SQL.get(sql)
        if action is None and sql not in D1_METADATA:
            raise ValueError('unexpected D1 SQL')
        if action:
            self.server.pages.append(action)
        else:
            self.server.metadata.add(sql)
        if action == 'bad-response':
            return {'success': True, 'result': []}
        with closing(sqlite3.connect(self.server.database)) as db:
            db.row_factory = sqlite3.Row
            try:
                records = [dict(row) for row in db.execute(sql)]
            except sqlite3.OperationalError as exc:
                if action != 'sql-error':
                    raise
                self.status_code = 400
                return {'success': False, 'errors': [{'message': str(exc), 'code': 7500}]}
            db.commit()
            changes = db.total_changes
        if action in ('insert', 'update', 'delete'):
            expected = {'insert': [(7, '写入甲')], 'update': [(7, '修改乙')], 'delete': []}
            with closing(sqlite3.connect(self.server.database)) as reader:
                actual = reader.execute('SELECT id,title FROM sample').fetchall()
            if changes != 1 or actual != expected[action]:
                raise ValueError('D1 independent readback failed')
            print('D1 independent readback', action, actual, flush=True)
        return {'success': True, 'result': [{'success': True, 'results': records, 'meta': {'changes': changes}}]}

    def warehouse(self, path, params):
        base = DB if self.server.engine == 'databricks' else SNOW
        engine = self.server.engine
        if path == base and self.command == 'POST':
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            if (body.get('warehouse_id' if base == DB else 'warehouse') != 'warehouse'
                    or body.get('catalog' if base == DB else 'database') != 'project'
                    or body.get('schema') != 'sales'):
                raise ValueError('unexpected warehouse, catalog or schema')
            statement = body['statement']
            if statement == 'SELECT Name FROM Slow':
                self.server.pages.append(engine + '-slow')
                self.server.marker.touch()
                time.sleep(1)
                if base == DB:
                    return {'statement_id': 'slow', 'status': {'state': 'RUNNING'}}
                self.status_code = 202
                return {'statementHandle': 'slow'}
            if statement == SQL:
                self.server.pages.append(engine + '-pending')
                if base == DB:
                    return {'statement_id': 'job', 'status': {'state': 'RUNNING'}}
                self.status_code = 202
                return {'statementHandle': 'job', 'statementStatusUrl': SNOW + '/job'}
            if 'current_version()' in statement.lower():
                rows = [['fixture']]
            elif statement in ('SHOW DATABASES', 'SHOW CATALOGS'):
                rows = [['project']]
            elif statement.startswith('SHOW SCHEMAS'):
                rows = [['sales']]
            elif statement.startswith('SHOW TABLES') or 'information_schema.' in statement.lower():
                rows = []
            else:
                raise ValueError('unexpected metadata query')
            if base == DB:
                return {'statement_id': 'probe', 'status': {'state': 'SUCCEEDED'},
                        'manifest': {'schema': {'columns': [{'name': 'name'}]}},
                        'result': {'data_array': rows}}
            return {'statementHandle': 'probe', 'resultSetMetaData': {'rowType': [{'name': 'name'}]},
                    'data': rows}
        if path == base + '/slow/cancel' and self.command == 'POST':
            self.server.pages.append(engine + '-cancel')
            return {}
        if self.command != 'GET':
            raise ValueError('expected GET')
        if path == base + '/job' and not params:
            self.server.pages.append(engine + '-1')
            if base == DB:
                return {'statement_id': 'job', 'status': {'state': 'SUCCEEDED'},
                        'manifest': {'schema': {'columns': [{'name': 'Name'}]}, 'total_row_count': 2},
                        'result': {'data_array': [['首页甲']], 'next_chunk_index': 1}}
            return {'statementHandle': 'job', 'data': [['首页甲']],
                    'resultSetMetaData': {'rowType': [{'name': 'Name', 'type': 'TEXT'}],
                                          'numRows': 2, 'partitionInfo': [{'rowCount': 1}, {'rowCount': 1}]}}
        if base == DB and path == DB + '/job/result/chunks/1':
            self.server.pages.append(engine + '-2')
            return {'chunk_index': 1, 'data_array': [['末页乙']]}
        if base == SNOW and path == SNOW + '/job' and params == {'partition': ['1']}:
            self.server.pages.append(engine + '-2')
            self.compress = True
            return {'data': [['末页乙']]}
        raise ValueError('unexpected statement endpoint')

    def respond(self):
        url = urlsplit(self.path)
        path, params = url.path, parse_qs(url.query)
        if self.headers.get('Authorization') != 'Bearer fixture-only':
            raise ValueError('unexpected authorization')
        if self.server.engine == 'cloudflare-d1':
            return self.d1(path)
        if self.server.engine in ('databricks', 'snowflake'):
            return self.warehouse(path, params)
        if path == BQ + '/datasets':
            return {'datasets': [{'datasetReference': {'datasetId': 'sales'}}]}
        if path == BQ + '/datasets/sales/tables':
            return {'tables': []}
        if path == SF + '/sobjects':
            return {'sobjects': []}
        if path == BQ + '/queries':
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            if 'FROM `project.sales.INFORMATION_SCHEMA.ROUTINES`' in body['query']:
                return {'jobComplete': True, 'rows': []}
            if body['query'] != SQL or body['defaultDataset'] != {'datasetId': 'sales', 'projectId': 'project'}:
                raise ValueError('unexpected query or dataset')
            self.server.pages.append('bigquery-1')
            return {'jobComplete': True, 'jobReference': {'jobId': 'job1', 'location': 'EU'},
                    'schema': {'fields': [{'name': 'Name', 'type': 'STRING'}]},
                    'rows': [{'f': [{'v': '首页甲'}]}], 'pageToken': 'a+/='}
        if path == BQ + '/queries/job1' and params.get('pageToken') == ['a+/='] and params.get('location') == ['EU']:
            self.server.pages.append('bigquery-2')
            return {'jobComplete': True, 'rows': [{'f': [{'v': '末页乙'}]}]}
        if path == SF + '/query' and params.get('q') == [SQL]:
            self.server.pages.append('salesforce-1')
            return {'done': False, 'records': [{'Name': '首页甲'}], 'nextRecordsUrl': SF + '/query/id-1'}
        if path == SF + '/query/id-1':
            self.server.pages.append('salesforce-2')
            return {'done': True, 'records': [{'Name': '末页乙'}]}
        raise ValueError('unexpected path')

    def do_GET(self):
        self.status_code = 200
        self.compress = False
        try:
            data = json.dumps(self.respond(), ensure_ascii=False).encode()
        except Exception as error:
            self.server.errors.append(str(error))
            self.send_error(400, str(error))
            return
        self.send_response(self.status_code)
        if self.compress:
            data = gzip.compress(data)
            self.send_header('Content-Encoding', 'gzip')
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    do_POST = do_GET


def run(engine):
    with tempfile.TemporaryDirectory() as root, ThreadingHTTPServer(('127.0.0.1', 0), Handler) as server:
        server.marker = Path(root) / 'started'
        server.engine = engine
        if engine == 'cloudflare-d1':
            server.metadata = set()
            server.database = Path(root) / 'fixture.sqlite'
            with closing(sqlite3.connect(server.database)) as db:
                db.execute('CREATE TABLE sample(id INTEGER PRIMARY KEY, title TEXT NOT NULL)')
                db.commit()
        server.pages, server.errors = [], []
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        config = dict(engine=engine, host='127.0.0.1', port=server.server_port,
                      password='', database='project', cloudPages=True)
        try:
            result = subprocess.run([os.environ['NETCATTY_TEST_BINARY'], '--ignored', '--exact',
                                     '--nocapture', '--test-threads=1',
                                     'shell::plugin_settings_tests::source_live::original_workbench'],
                                    env=dict(os.environ, NETCATTY_WAREHOUSE_STARTED=str(server.marker)),
                                    input=json.dumps(config), text=True, timeout=90)
        finally:
            server.shutdown()
            worker.join()
        expected = [engine + '-1', engine + '-2']
        if engine in ('databricks', 'snowflake'):
            expected[:0] = [engine + '-slow', engine + '-cancel', engine + '-pending']
        if engine == 'cloudflare-d1':
            expected = list(D1_SQL.values())
            if server.metadata != D1_METADATA:
                raise RuntimeError(('missing D1 metadata', D1_METADATA - server.metadata))
        if server.errors or server.pages != expected:
            raise RuntimeError((engine, server.errors, server.pages))
        result.check_returncode()


if __name__ == '__main__':
    for name in ('cloudflare-d1', 'bigquery', 'salesforce', 'databricks', 'snowflake'):
        run(name)
