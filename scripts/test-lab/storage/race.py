"""Compare stale and overlapping If-Match writes on a fresh lab object."""
import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
from http.client import HTTPConnection
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import threading
import time

os.umask(0o077)
root = Path(sys.argv[1])
cfg = json.loads((root / 'connections.json').read_text())['webdav']
port = int(re.fullmatch(r'http://127\.0\.0\.1:(\d+)', cfg['url'])[1])
auth = base64.b64encode((cfg['username'] + ':' + cfg['password']).encode()).decode()
out = Path(tempfile.mkdtemp(dir=root, prefix='race-'))
path = '/' + out.name + '.json'
gate = threading.Barrier(2, timeout=5)


def request(body=None, tag=None, overlap=False):
    with_body = body is not None
    conn = HTTPConnection('127.0.0.1', port, timeout=10)
    try:
        conn.putrequest('PUT' if with_body else 'GET', path)
        conn.putheader('Authorization', 'Basic ' + auth)
        if tag:
            conn.putheader('If-Match', tag)
        if with_body:
            conn.putheader('Content-Length', str(len(body)))
        conn.endheaders()
        if overlap:
            gate.wait()
            time.sleep(.25)
        if with_body:
            conn.send(body)
        res = conn.getresponse()
        return res.status, res.getheader('ETag'), res.read()
    finally:
        conn.close()


def put(body, tag=None, overlap=False):
    return request(body, tag, overlap)[0]


def read():
    code, tag, body = request()
    if code != 200 or not tag or tag.startswith('W/'):
        sys.exit('Missing strong ETag')
    return tag, body


base, left, right = [json.dumps({'version': v, 'label': label}).encode()
                     for v, label in [(1, 'base'), (2, 'left'), (2, 'right-long')]]
for name, data in [('base', base), ('left', left), ('right', right)]:
    (out / name).write_bytes(data)
if put(base) != 201:
    sys.exit('Cannot create fixture')
old, _ = read()
if put(left, old) not in (200, 204):
    sys.exit('Cannot replace equal-size fixture')
new_tag, changed = read()
if changed != left:
    sys.exit('Equal-size fixture readback failed')
same_tag = new_tag == old
equal_size_status = put(right, old)
(out / 'equal-final').write_bytes(read()[1])
put(base)
old, _ = read()
first = put(right, old)
stale = put(left, old)
if first not in (200, 204) or stale != 412 or read()[1] != right:
    sys.exit(f'Sequential control failed: {first}, {stale}')
put(base)
tag, current = read()
if current != base:
    sys.exit('Cannot restore base')
with ThreadPoolExecutor(2) as pool:
    codes = list(pool.map(lambda b: put(b, tag, True), (left, right)))
final = read()[1]
(out / 'final').write_bytes(final)
result = dict(equal_size_tag_reused=same_tag, equal_size_status=equal_size_status,
              control=[first, stale], overlap=codes, final={left: 'left', right: 'right'}.get(final, 'other'),
              sha256=hashlib.sha256(final).hexdigest())
(out / 'result.json').write_text(json.dumps(result))
print(out, result)
if sorted(codes) not in ([200, 412], [204, 412]) or final != (right if codes[0] == 412 else left):
    sys.exit('Overlapping writes did not preserve a single acknowledged winner')
if equal_size_status != 412 or (out / 'equal-final').read_bytes() != left:
    sys.exit('Stale writer was not rejected after equal-size replacement')
