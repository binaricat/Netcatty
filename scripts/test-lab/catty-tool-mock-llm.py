#!/usr/bin/env python3
"""Scripted OpenAI-compatible mock for real Catty tool runs.

The app talks to this server exactly as it talks to a real provider: it streams one
assistant tool call per request, executes the tool for real, and sends the tool result
back as the next request. Every tool result the app produced is appended to the log, so
the log is the evidence of what the tool actually returned.

usage: catty-tool-mock-llm.py PORT PLAN.json LOG.jsonl [GATE_DIR]

plan = {
  "steps": [
    {"tool": "vault_hosts_import", "arguments": {...}},
    {"tool": "snippets_run", "arguments": {"sessionId": "@0.sessions[0].sessionId"}, "gate": "after-start"}
  ],
  "final": "done"
}

An argument string that starts with "@" is resolved against an earlier tool result:
"@<stepIndex>.<path>", where path uses dots and [i] indexes, e.g.
"@0.sessions[0].sessionId". A step with "gate" waits until GATE_DIR/<gate> exists, so
the driver can inspect the real world (an open tunnel, a written vault) between calls.
"""
import json
import os
import re
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1])
PLAN = json.load(open(sys.argv[2]))
LOG_PATH = sys.argv[3]
GATE_DIR = sys.argv[4] if len(sys.argv) > 4 else None
RESULTS = []
FINAL_SENT = False


def log(entry):
    with open(LOG_PATH, "a") as handle:
        handle.write(json.dumps(entry, ensure_ascii=False) + "\n")
        handle.flush()


def parse_content(content):
    if isinstance(content, str):
        try:
            return json.loads(content)
        except ValueError:
            return content
    return content


def resolve_path(value, root):
    node = root
    for part in re.findall(r"[^.\[\]]+", value):
        if node is None:
            return None
        if isinstance(node, list):
            try:
                node = node[int(part)]
            except (ValueError, IndexError):
                return None
        elif isinstance(node, dict):
            node = node.get(part)
        else:
            return None
    return node


def deep_find(node, key):
    """Last resort when the path does not match: first value stored under `key`."""
    if isinstance(node, dict):
        if key in node and not isinstance(node[key], (dict, list)):
            return node[key]
        for item in node.values():
            found = deep_find(item, key)
            if found is not None:
                return found
    elif isinstance(node, list):
        for item in node:
            found = deep_find(item, key)
            if found is not None:
                return found
    return None


def resolve(value):
    if isinstance(value, str) and value.startswith("@"):
        head, _, path = value[1:].partition(".")
        try:
            root = RESULTS[int(head)]
        except (ValueError, IndexError):
            return value
        resolved = resolve_path(path, root)
        if resolved is None and path:
            resolved = deep_find(root, path.split(".")[-1].strip("[]"))
        return value if resolved is None else resolved
    if isinstance(value, dict):
        return {key: resolve(item) for key, item in value.items()}
    if isinstance(value, list):
        return [resolve(item) for item in value]
    return value


def sse(obj):
    return ("data: " + json.dumps(obj) + "\n\n").encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        sys.stderr.write("[catty-mock] " + (fmt % args) + "\n")

    def do_POST(self):
        global FINAL_SENT
        length = int(self.headers.get("Content-Length", "0") or 0)
        body = json.loads(self.rfile.read(length) or b"{}")
        messages = body.get("messages", [])
        tool_messages = [m for m in messages if m.get("role") == "tool"]
        while len(RESULTS) < len(tool_messages):
            message = tool_messages[len(RESULTS)]
            parsed = parse_content(message.get("content"))
            RESULTS.append(parsed)
            log({
                "event": "result",
                "index": len(RESULTS) - 1,
                "tool_call_id": message.get("tool_call_id"),
                "content": parsed,
                "raw": message.get("content"),
            })
        index = len(tool_messages)
        steps = [] if FINAL_SENT else PLAN.get("steps", [])
        model = body.get("model", "mock")
        base = {"id": f"mock-{index}", "object": "chat.completion.chunk",
                "created": int(time.time()), "model": model}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()
        if index < len(steps):
            step = steps[index]
            gate = step.get("gate")
            if gate and GATE_DIR:
                log({"event": "gate", "index": index, "gate": gate})
                path = os.path.join(GATE_DIR, gate)
                deadline = time.monotonic() + 120
                while not os.path.exists(path) and time.monotonic() < deadline:
                    time.sleep(0.1)
            arguments = resolve(step.get("arguments", {}))
            log({"event": "call", "index": index, "tool": step["tool"], "arguments": arguments})
            chunk = dict(base, choices=[{"index": 0, "delta": {"role": "assistant", "tool_calls": [{
                "index": 0, "id": f"call_mock_{index}", "type": "function",
                "function": {"name": step["tool"], "arguments": json.dumps(arguments)}}]},
                "finish_reason": None}])
            self.wfile.write(sse(chunk))
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {}, "finish_reason": "tool_calls"}])))
        else:
            text = PLAN.get("final", "done")
            if not FINAL_SENT:
                log({"event": "final", "index": index, "content": text})
                FINAL_SENT = True
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {"role": "assistant", "content": text},
                                                     "finish_reason": None}])))
            self.wfile.write(sse(dict(base, choices=[{"index": 0, "delta": {}, "finish_reason": "stop"}])))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", PORT), Handler) as server:
        log({"event": "start", "port": server.server_port, "steps": [s["tool"] for s in PLAN.get("steps", [])]})
        server.serve_forever()
