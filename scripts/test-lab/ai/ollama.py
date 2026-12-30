"""Opt-in, two-turn Catty fixture. No network or credential access by default."""
import argparse
import http.client
import json
import os
import re
import stat
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

MODEL = 'gpt-oss:20b'
PATH = '/v1/chat/completions'
HISTORY = [
    {'role': 'user', 'content': 'Remember the code MAPLE-473. Reply exactly: I have stored the code for the next turn.'},
    {'role': 'assistant', 'content': 'I have stored the code for the next turn.'},
    {'role': 'user', 'content': 'What was the code? Reply only with the code.'},
]


def credential():
    directory = Path.home() / '.config' / 'netcatty-test'
    fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        info = os.fstat(fd)
        if info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o700:
            raise PermissionError
        with os.fdopen(os.open('ollama-keys.txt', os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)) as f:
            info = os.fstat(f.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o600:
                raise PermissionError
            return next(line.strip() for line in f if re.fullmatch(r'[\w-]{24,}\.[\w-]{16,}', line.strip(), re.ASCII))
    finally:
        os.close(fd)


def payload(request, turn):
    if turn not in (0, 1) or request.get('model') != MODEL or request.get('stream') is not True:
        raise ValueError
    messages = request['messages']
    if messages and messages[0].get('role') == 'system':
        messages = messages[1:]
    expected = HISTORY[:1 + 2 * turn]
    if messages != expected:
        raise ValueError
    # Never forward the incoming body, headers, system context or tool catalog.
    return json.dumps(dict(model=MODEL, stream=True, messages=expected, max_tokens=180))


class HttpStatusError(ValueError):
    pass


def upstream(conn, body, key):
    conn.request('POST', PATH, body, {'Authorization': 'Bearer ' + key, 'Content-Type': 'application/json'})
    response = conn.getresponse()
    if response.status != 200:
        raise HttpStatusError
    return response


def text_frame(data):
    choice, = json.loads(data)['choices']
    delta = choice['delta']
    if not isinstance(delta, dict) or delta.get('role', 'assistant') != 'assistant':
        raise ValueError
    if any(v is not None and (k not in ('role', 'content', 'reasoning', 'reasoning_content') or not isinstance(v, str))
           for k, v in delta.items()):
        raise ValueError
    reason = choice.get('finish_reason')
    if reason not in (None, 'stop'):
        raise ValueError
    return json.dumps({'choices': [{'index': 0, 'delta': {k:v for k,v in delta.items() if v is not None},
                                    'finish_reason': reason}]}).encode()


class Handler(BaseHTTPRequestHandler):
    timeout = 10

    def log_message(self, *args):
        pass

    def do_POST(self):
        self.connection.settimeout(10)
        try:
            size = int(self.headers['Content-Length'])
            if self.path != PATH or not 0 < size <= 1024 * 1024:
                raise ValueError
            body = payload(json.loads(self.rfile.read(size)), self.server.turn)
        except (ValueError, TypeError, AttributeError, KeyError, OSError):
            self.send_error(400)
            return
        self.server.turn += 1
        conn = http.client.HTTPSConnection('ollama.com', timeout=30)
        stage = 'upstream'
        try:
            response = upstream(conn, body, self.server.key)
            stage = 'client-write'
            self.send_response(200)
            self.send_header('Content-Type', 'text/event-stream')
            self.end_headers()
            frames = 0
            stage = 'upstream'
            for line in response:
                if not line.startswith(b'data: '):
                    continue
                data = line[6:].strip()
                if data == b'[DONE]':
                    stage = 'client-write'
                    self.wfile.write(b'data: [DONE]\n\n')
                    print(f'turn={self.server.turn} frames={frames} done', flush=True)
                    return
                stage = 'invalid-frame'
                frame = text_frame(data)
                if self.server.key.encode() in frame:
                    raise ValueError
                stage = 'client-write'
                self.wfile.write(b'data: ' + frame + b'\n\n')
                frames += 1
                stage = 'upstream'
                time.sleep(0.04)
            stage = 'missing-done'
        except HttpStatusError:
            stage = 'http-status'
        except TimeoutError:
            stage = 'timeout'
        except Exception:
            # Never log raw exceptions, response data or request credentials.
            pass
        finally:
            conn.close()
        self.server.turn = 2
        print(f'Stopped: {stage}', flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--live', action='store_true')
    if not parser.parse_args().live:
        parser.exit(message='Disabled. Run the offline tests first.\n')
    try:
        with HTTPServer(('127.0.0.1', 0), Handler) as server:
            server.key = credential()
            server.turn = 0
            server.timeout = 1
            deadline = time.monotonic() + 300
            print(f'http://127.0.0.1:{server.server_port}/v1', flush=True)
            while server.turn < 2 and time.monotonic() < deadline:
                server.handle_request()
    except KeyboardInterrupt:
        pass
    except Exception:
        parser.exit(1, 'Cannot start fixture. Check local permissions and configuration.\n')
