import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def sse(obj):
    return ("data: " + json.dumps(obj) + "\n\n").encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        sys.stderr.write("[mock] " + (fmt % args) + "\n")

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0") or 0)
        body = json.loads(self.rfile.read(length) or b"{}")
        messages = body.get("messages", [])
        has_tool_result = any(m.get("role") == "tool" for m in messages)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        model = body.get("model", "mock")
        base = {"id": "mock-1", "object": "chat.completion.chunk", "created": int(time.time()), "model": model}
        if not has_tool_result and body.get("tools"):
            chunk = dict(base, choices=[{"index": 0, "delta": {"role": "assistant", "tool_calls": [{
                "index": 0, "id": "call_mock_1", "type": "function",
                "function": {"name": "scripts_runs_list", "arguments": json.dumps({})}}]}, "finish_reason": None}])
            self.wfile.write(sse(chunk))
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {}, "finish_reason": "tool_calls"}])))
        else:
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {"role": "assistant", "content": "Listed script runs."}, "finish_reason": None}])))
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {}, "finish_reason": "stop"}])))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 18080
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
