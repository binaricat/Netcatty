"""Observe SQL_BATCH from a real GPUI grid. Loopback TDS fixture, no SQL execution."""
import json
import os
import re
import secrets
import socketserver
import struct
import subprocess
import threading
import tempfile
import time
from pathlib import Path


def text(value):
    data = value.encode('utf-16le')
    return bytes([len(data) // 2]) + data


def done(count=0):
    return struct.pack('<BHHQ', 0xfd, 16 if count else 0, 0, count)


def result(names, rows):
    names = names.split()
    data = bytearray(struct.pack('<BH', 0x81, len(names)))
    for name in names:
        data.extend(bytes.fromhex('00000000 0100 e7 401f 0904d00034') + text(name))
    for row in rows:
        assert len(row) == len(names)
        data.append(0xd1)
        for cell in row:
            value = str(cell).encode('utf-16le')
            data.extend(struct.pack('<H', len(value)) + value)
    return data + done(len(rows))


def mixed_result():
    # TDS COLMETADATA has a separate five-byte collation for every
    # VARCHAR. Split the last PLP value inside a UTF-8 code point.
    columns = [
        ('western', '0904d00034', 'cp1252', 'Café €'),
        ('simplified', '0408d00000', 'gbk', '中文测试'),
        ('traditional', '0404d00000', 'big5', '繁體字'),
        ('modern', '0904d02400', 'utf-8', '跨页🧪'),
    ]
    metadata = bytearray(struct.pack('<BH', 0x81, len(columns)))
    row = bytearray([0xd1])
    for name, collation, encoding, value in columns:
        plp = name == 'modern'
        metadata.extend(struct.pack('<IHBH', 0, 1, 0xa7, 0xffff if plp else 32))
        metadata.extend(bytes.fromhex(collation) + text(name))
        raw = value.encode(encoding)
        if plp:
            row.extend(struct.pack('<Q', len(raw)))
            for part in (raw[:-2], raw[-2:], b''):
                row.extend(struct.pack('<I', len(part)) + part)
        else:
            row.extend(struct.pack('<H', len(raw)) + raw)
    return metadata + row + done(1)


class Grid:
    def __init__(self, gate):
        self.gate = gate
        self.title = None
        self.writes = []
        self.mixed_reads = 0

    def query(self, sql):
        sql = ' '.join(sql.strip().rstrip(';').split())
        print(sql[:128], flush=True)
        if sql.startswith("SELECT CAST(N'Café €'") and sql.endswith(" AS modern"):
            self.mixed_reads += 1
            return mixed_result()
        if '@@VERSION' in sql:
            return result('version', [['TDS fixture']])
        if 'sys.databases' in sql:
            return result('name owner collation_name', [['probe', 'sa', 'SQL_Latin1_General_CP1_CI_AS']])
        if 'sys.columns c' in sql and 'sys.types ty' in sql:
            return result('name data_type max_length precision scale is_nullable is_identity default_value',
                          [['id', 'int', 4, 10, 0, 0, 0, ''], ['title', 'nvarchar', 100, 0, 0, 1, 0, '']])
        if 'sys.indexes i' in sql:
            return result('name is_unique is_primary_key type_desc col_name key_ordinal',
                          [['PK_sample', 1, 1, 'CLUSTERED', 'id', 1]])
        if 'sys.tables t' in sql and 'SUM(p.rows)' in sql:
            return result('name schema_name row_count', [['gpui_sample', 'dbo', int(self.title is not None)]])
        if 'USER_NAME(principal_id)' in sql:
            return result('name owner', [['dbo', 'sa']])
        if sql.startswith('SELECT COUNT(*) AS total_rows'):
            return result('total_rows', [[int(self.title is not None)]])
        if 'FETCH NEXT' in sql or sql.startswith('SELECT id, title FROM gpui_sample'):
            return result('id title', [] if self.title is None else [[2, self.title]])
        if sql.startswith('SELECT title FROM gpui_sample'):
            return result('title', [] if self.title is None else [[self.title]])
        if sql.startswith('SELECT id FROM gpui_sample'):
            return result('id', [] if self.title is None else [[2]])
        if sql.startswith(('INSERT INTO ', 'UPDATE ', 'DELETE FROM ')):
            if '[gpui_sample]' in sql:
                self.writes.append(sql)
                if len(self.writes) == 1:
                    (self.gate / 'insert').touch()
                    deadline = time.monotonic() + 7
                    while not (self.gate / 'resume').exists():
                        assert time.monotonic() < deadline, 'commit observation timed out'
                        time.sleep(0.01)
            if sql.startswith('DELETE'):
                self.title = None
            else:
                # This grid has a numeric id and a single text value. Ignore
                # the quoted key in the UPDATE predicate.
                prefix, value = re.findall(r"(N?)'([^']*)'", sql.partition(' WHERE ')[0])[-1]
                self.title = value if prefix else value.encode('cp1252', 'replace').decode('cp1252')
                print('Stored title', self.title, flush=True)
            return done(1)
        return done()


class Peer(socketserver.StreamRequestHandler):
    def handle(self):
        self.request.settimeout(45)
        while header := self.rfile.read(8):
            kind, flags, size = struct.unpack('>BBH', header[:4])
            assert flags & 1 and size >= 8
            payload = self.rfile.read(size - 8)
            if kind == 0x12:
                response = bytes.fromhex('00000b0006 0100110001 ff 100004010000 02')
            elif kind == 0x10:
                ack = bytes.fromhex('0174000004') + text('fixture') + bytes.fromhex('10000401')
                response = struct.pack('<BH', 0xad, len(ack)) + ack + done()
            else:
                assert kind == 1
                offset, = struct.unpack_from('<I', payload)
                response = self.server.grid.query(payload[offset:].decode('utf-16le'))
            self.wfile.write(struct.pack('>BBHHBB', 4, 1, 8 + len(response), 0, 1, 0) + response)


def run():
    with tempfile.TemporaryDirectory() as gate, socketserver.ThreadingTCPServer(('127.0.0.1', 0), Peer) as server:
        grid = server.grid = Grid(Path(gate))
        config = dict(engine='sqlserver', host='127.0.0.1', port=server.server_address[1],
                      username='sa', database='probe', password=secrets.token_hex(16))
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            test = 'shell::plugin_settings_tests::source_live::original_workbench'
            child = subprocess.run([os.environ['NETCATTY_TEST_BINARY'], '--ignored', '--exact',
                                    '--nocapture', '--test-threads=1', test],
                                   input=json.dumps(config), text=True, stdout=subprocess.PIPE,
                                   env={**os.environ, 'NETCATTY_MSSQL_UNICODE': '1', 'NETCATTY_TDS_COMMIT_GATE': gate}, timeout=120)
            print(child.stdout)
            child.check_returncode()
            assert 'test result: ok. 1 passed;' in child.stdout
            assert grid.writes == [
                "INSERT INTO [probe].[dbo].[gpui_sample] ([id], [title]) VALUES (2, N'grid-before')",
                "UPDATE [probe].[dbo].[gpui_sample] SET [title] = N'来自表格' WHERE [id] = N'2'",
                "DELETE FROM [probe].[dbo].[gpui_sample] WHERE [id] = N'2'",
            ], grid.writes
            assert grid.mixed_reads == 1
            assert grid.title is None
        finally:
            server.shutdown()
            worker.join()


if __name__ == '__main__':
    run()
