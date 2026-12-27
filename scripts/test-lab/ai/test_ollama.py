import io
import json
import unittest
from contextlib import redirect_stdout
from unittest.mock import Mock, patch

import ollama


class Relay(unittest.TestCase):
    def test_only_fixture_history(self):
        for turn, size in enumerate((1, 3)):
            messages = ollama.HISTORY[:size]
            request = dict(model='gpt-oss:20b', stream=True, tools=['discard'],
                           messages=[dict(role='system', content='discard')] + messages)
            self.assertEqual(json.loads(ollama.payload(request, turn)),
                             dict(model='gpt-oss:20b', stream=True, messages=messages, max_tokens=180))
            for change in [dict(model='other'), dict(stream=False), dict(messages=[]),
                           dict(messages=[dict(role='user', content='other')]),
                           dict(messages=messages + [dict(role='tool', content='other')])]:
                with self.assertRaises(ValueError):
                    ollama.payload({**request, **change}, turn)
            with self.assertRaises(ValueError):
                ollama.payload(request, 1 - turn)

    def test_no_redirect_or_retry(self):
        for status in (301, 302, 307, 308, 429):
            conn = Mock()
            conn.getresponse.return_value.status = status
            with self.assertRaises(ValueError):
                ollama.upstream(conn, '{}', 'fixture')
            conn.request.assert_called_once()
            self.assertEqual(conn.request.call_args.args[:2], ('POST', '/v1/chat/completions'))

    def test_relay_reports_only_fixed_categories_and_stops(self):
        request = json.dumps(dict(model=ollama.MODEL, stream=True, messages=ollama.HISTORY[:1])).encode()
        done = b'data: [DONE]\n'
        for expected, status, stream, failure in [
            ('Stopped: http-status', 429, done, None),
            ('Stopped: timeout', 200, TimeoutError('private'), None),
            ('Stopped: upstream', 200, ConnectionResetError('private'), None),
            ('Stopped: invalid-frame', 200, b'data: private\n', None),
            ('Stopped: missing-done', 200, b': private\n', None),
            ('Stopped: client-write', 200, done, BrokenPipeError('private')),
            ('turn=1 frames=1 done', 200, b'data: {"choices":[{"delta":{"content":"ok"}}]}\n' + done, None),
        ]:
            with self.subTest(expected), patch.object(ollama.http.client, 'HTTPSConnection') as https:
                handler = Mock(path=ollama.PATH, headers={'Content-Length': str(len(request))},
                               rfile=io.BytesIO(request), server=Mock(turn=0, key='private'))
                handler.wfile.write.side_effect = failure
                conn = https.return_value
                if isinstance(stream, Exception):
                    conn.getresponse.side_effect = stream
                else:
                    response = io.BytesIO(stream)
                    response.status = status
                    conn.getresponse.return_value = response
                with redirect_stdout(io.StringIO()) as log:
                    ollama.Handler.do_POST(handler)
                self.assertEqual(log.getvalue(), expected + '\n')
                self.assertEqual(handler.server.turn, 2 if expected.startswith('Stopped') else 1)

    def test_text_only(self):
        def frame(delta):
            return ollama.text_frame(json.dumps({'choices': [{'delta': delta}]}))
        self.assertEqual(json.loads(frame({'content': 'ok'}))['choices'][0]['delta'], {'content': 'ok'})
        for field in ('tool_calls', 'function_call'):
            with self.assertRaises(ValueError):
                frame({field: [{'name': 'fixture'}]})


if __name__ == '__main__':
    unittest.main()
