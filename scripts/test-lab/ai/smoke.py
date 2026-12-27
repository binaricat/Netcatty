"""Exercise the existing Catty mock without an app, provider, or tool executor."""
import json
import subprocess
import sys
import tempfile
import time
import unittest
from http.client import HTTPConnection
from pathlib import Path


class CattyMock(unittest.TestCase):
    def test_stream(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name)
        plan, log = root / 'plan.json', root / 'events.jsonl'
        plan.write_text(json.dumps({'steps': [
            {'tool': 'fixture_list'},
            {'tool': 'fixture_read', 'arguments': {'name': '@0.items[0].name'}},
        ], 'final': 'fixture complete'}))
        script = Path(__file__).resolve().parents[1] / 'catty-tool-mock-llm.py'
        child = subprocess.Popen([sys.executable, '-I', str(script), '0', str(plan), str(log)], cwd=root)
        self.addCleanup(child.wait, timeout=5)
        self.addCleanup(child.terminate)
        deadline = time.monotonic() + 5
        while not log.exists() or not log.read_bytes().endswith(b'\n'):
            self.assertIsNone(child.poll(), 'mock exited before binding')
            self.assertLess(time.monotonic(), deadline, 'mock did not start')
            time.sleep(0.02)
        port = json.loads(log.read_text())['port']
        messages = [{'role': 'user', 'content': 'fixture'}]

        def stream(reason):
            conn = HTTPConnection('127.0.0.1', port, timeout=5)
            try:
                conn.request('POST', '/v1/chat/completions', json.dumps({'messages': messages}))
                response = conn.getresponse()
                self.assertEqual(response.status, 200)
                self.assertEqual(response.getheader('Content-Type'), 'text/event-stream')
                frames = response.read().decode().strip().split('\n\n')
                self.assertEqual(frames[-1], 'data: [DONE]')
                first, last = [json.loads(frame[6:])['choices'][0] for frame in frames[:-1]]
                self.assertEqual(last['finish_reason'], reason)
                return first['delta']
            finally:
                conn.close()

        for name, args, result in [
            ('fixture_list', {}, {'items': [{'name': 'sample.txt'}]}),
            ('fixture_read', {'name': 'sample.txt'}, {'text': 'synthetic'}),
        ]:
            delta = stream('tool_calls')
            call, = delta['tool_calls']
            self.assertEqual(call['function']['name'], name)
            self.assertEqual(json.loads(call['function']['arguments']), args)
            messages.extend([delta, {'role': 'tool', 'tool_call_id': call['id'], 'content': json.dumps(result)}])
        self.assertEqual(stream('stop')['content'], 'fixture complete')
        events = [json.loads(line)['event'] for line in log.read_text().splitlines()]
        self.assertEqual(events, ['start', 'call', 'result', 'call', 'result', 'final'])


if __name__ == '__main__':
    unittest.main()
