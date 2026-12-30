#!/usr/bin/python3
"""Self-contained loopback-only OpenCode protocol fixture."""
import base64
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import queue
import sys
from urllib.parse import urlsplit, parse_qs

mode = Path("mode").read_text()
Path("pid").write_text(str(os.getpid()))
assert sys.argv[1:3] == ["serve", "--hostname=127.0.0.1"]
port = int(sys.argv[3].split("=")[1])
password = os.environ["OPENCODE_SERVER_PASSWORD"]
assert len(password) >= 32 and password not in str(sys.argv)
assert os.environ["OPENCODE_SERVER_USERNAME"] == "opencode"
config = json.loads(os.environ["OPENCODE_CONFIG_CONTENT"])
assert config["permission"]["question"] == "allow"
assert config["permission"]["edit"] == config["permission"]["webfetch"] == "deny"
assert config["permission"]["bash"] == ("ask" if mode == "permission" else "deny")
assert config["share"] == "disabled" and not config["autoupdate"]
token = "Basic " + base64.b64encode(("opencode:" + password).encode()).decode()
events = queue.Queue()
session = "ses_previous" if mode == "resume" else "ses_fixture"


def emit(kind, props=None, sid=session):
    events.put({"payload": {"type": kind, "properties": dict({"sessionID": sid}, **(props or {}))}})


def part(text, **options):
    emit("message.part.updated", {"part": dict({"type": "text", "id": "p", "text": text, "messageID": "assistant"}, **options)})


def finish():
    part("猫")
    emit("message.part.delta", {"partID": "p", "field": "text", "delta": "ok"})
    part("猫ok")
    if mode == "usage":
        for mid, count in [("assistant", 1), ("assistant", 5), ("next", 3)]:
            emit("message.updated", {"info": {"id":mid, "role":"assistant",
                "tokens":{"input":count,"output":2,"cache":{"read":3,"write":1}}}})
    emit("session.idle")


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, obj, status=200):
        data = json.dumps(obj).encode() if obj is not None else b""
        self.send_response(status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = urlsplit(self.path).path
        if self.headers.get("Authorization") != token:
            return self.reply([], 200 if mode == "noauth" else 401)
        if path == "/question":
            if mode == "redirect":
                self.send_response(307)
                self.send_header("Location", "/wrong")
                self.end_headers()
                return
            return self.reply([])
        if path != "/global/event":
            Path("wrong").touch()
            return self.reply(None, 404)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream; charset=utf-8")
        self.end_headers()
        self.wfile.write(b": connected\r\n\r\n")
        while True:
            payload = events.get()
            packet = ("data: " + json.dumps(payload, ensure_ascii=False) + "\r\n\r\n").encode()
            self.wfile.write(packet[:9])
            self.wfile.write(packet[9:])
            self.wfile.flush()

    def do_POST(self):
        assert self.headers.get("Authorization") == token
        url = urlsplit(self.path)
        assert parse_qs(url.query)["directory"][0] == str(Path("directory").read_text())
        size = int(self.headers.get("Content-Length", "0"))
        data = json.loads(self.rfile.read(size)) if size else None
        with Path("trace").open("a") as log:
            print(json.dumps([url.path, data]), file=log)
        if url.path == "/session":
            assert mode != "resume" and data["title"] == "Netcatty OpenCode"
            return self.reply({"id": session})
        if url.path == "/session/" + session + "/abort":
            Path("aborted").touch()
            return self.reply(True)
        if url.path == "/session/" + session + "/prompt_async":
            assert data == {"parts": [{"type": "text", "text": "local"}], "system": "fixture", "model": {"providerID": "provider", "modelID": "org/model"}}
            self.reply(None, 204)
            emit("session.idle", sid="foreign")
            emit("message.part.updated", {"part": {"sessionID":"foreign", "type":"text", "text":"ignored"}})
            emit("message.updated", {"info": {"id": "user", "role": "user"}})
            part("ignored", messageID="user")
            emit("message.updated", {"info": {"id":"assistant", "role":"assistant"}})
            part("plan", type="reasoning", id="r")
            if mode in ("questions","cancel","decline","reply-failed"):
                payload = {"id":"req/1?#","questions":[{"question":"Choose","multiple":True,"options":[{"label":"Alpha","description":"one"},{"label":"Beta"}]},{"question":"Note"}]}
                emit("question.asked",payload,sid="foreign")
                emit("question.asked",payload)
                emit("question.asked",payload)
                if mode=="questions":
                    emit("question.asked",{"id":"q2","questions":[{"question":"Next?"}]})
                part("猫")
            elif mode=="invalid":
                emit("question.asked",{"id":"bad","questions":[{"question":" "}]})
            elif mode=="permission":
                emit("permission.asked",{"id":"perm","permission":"bash","patterns":["fixture"]})
            elif mode=="error":
                emit("session.error",{"error":password})
            else:
                finish()
        elif url.path == "/question/req%2F1%3F%23/reply":
            assert data == {"answers":[["Beta","Alpha"],["note"]]}
            self.reply(mode!="reply-failed")
        elif url.path == "/permission/perm/reply":
            assert data == {"reply":"once"}
            self.reply(True)
            finish()
        elif url.path.endswith("/reject"):
            self.reply(True)
            finish()
        else:
            self.reply(None, 400)


http = ThreadingHTTPServer(("127.0.0.1", port), Handler)
url = "http://127.0.0.1:" + str(port)
if mode == "wrongport":
    url = "http://127.0.0.1:0"
if mode == "wronghost":
    url = "http://localhost:" + str(port)
print("opencode server listening on " + url, flush=True)
http.serve_forever()
