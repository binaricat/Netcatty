"""Controlled Pulsar HTTP replies to check the workbench retry path."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
import subprocess
from threading import Thread
from urllib.parse import urlsplit

TOPIC = "gpui_sample"
NAMESPACE = "/admin/v2/persistent/public/default"
PATH = NAMESPACE + "/" + TOPIC
PAYLOAD = '{"event":"已发送","id":17}'


class Fixture(BaseHTTPRequestHandler):
    def reply(self, value, status=200):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        path = urlsplit(self.path).path
        data = {
            "/admin/v2/brokers/health": "ok",
            "/admin/v2/tenants": ["public"],
            "/admin/v2/brokers/active": ["local"],
            "/admin/v2/namespaces/public": ["public/default"],
            NAMESPACE: ["persistent://public/default/" + TOPIC] if self.server.created else [],
            PATH + "/subscriptions": [],
        }
        if path == PATH + "/examinemessage" and len(self.server.sent) == 3:
            self.send_response(200)
            self.send_header("X-Pulsar-Message-ID", "7:1:-1")
            self.end_headers()
            self.wfile.write(self.server.sent[2]["messages"][0]["payload"].encode())
        elif path in data:
            self.reply(data[path])
        else:
            self.reply({}, 404)

    def do_PUT(self):
        assert self.path == PATH and not self.server.created
        self.server.created = True
        self.reply({})

    def do_DELETE(self):
        assert self.path == PATH and self.server.created
        self.server.created = False
        self.reply({})

    def do_POST(self):
        assert self.path == "/topics/persistent/public/default/" + TOPIC
        self.server.sent.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        replies = [
            [{"errorCode": 2, "errorMsg": "quota exceeded"}],
            [],
            [{"errorCode": 0, "messageId": "7:1:-1"}],
        ]
        self.reply({"messagePublishResults": replies[len(self.server.sent) - 1]})


def run(engine):
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        server.created = False
        server.sent = []
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            config = dict(engine=engine, host="127.0.0.1", port=server.server_port, password="", pulsarRetry=True)
            subprocess.run([
                os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact", "--nocapture",
                "--test-threads=1", "shell::plugin_settings_tests::source_live::original_workbench",
            ], input=json.dumps(config), text=True, timeout=100, check=True)
        finally:
            server.shutdown()
            thread.join()
        assert not server.created
        assert server.sent == [{"messages": [{"payload": PAYLOAD, "key": TOPIC}]}] * 3, server.sent
        print(engine, "explicit retries and deletion passed", flush=True)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with Python assertions enabled")
    for engine in ["pulsar", "mq"]:
        run(engine)
