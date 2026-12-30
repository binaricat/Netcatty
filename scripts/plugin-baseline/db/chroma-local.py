"""Run the GPUI document controls against an isolated ChromaDB 0.6.3."""
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def exercise(server, port):
    base = f"http://127.0.0.1:{port}/api/v2/"
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def request(route, data=None):
        if server.poll() is not None:
            raise RuntimeError("ChromaDB stopped")
        req = urllib.request.Request(base + route)
        if data is not None:
            req.data = json.dumps(data).encode()
            req.add_header("Content-Type", "application/json")
        with client.open(req, timeout=4) as response:
            return json.load(response)

    for _ in range(8):
        try:
            version = request("version")
            break
        except (urllib.error.URLError, TimeoutError):
            time.sleep(0.2)
    else:
        raise TimeoutError("No ChromaDB")
    assert version == "0.6.3", version
    path = "tenants/default_tenant/databases/default_database/collections"
    collection = request(path, {"name": "gpui_sample"})
    read = path + "/" + collection["id"] + "/get"
    assert request(read, {})["ids"] == []
    result = subprocess.run([
        os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact", "--nocapture",
        "--test-threads=1", "shell::plugin_settings_tests::source_live::original_workbench",
    ], input=json.dumps(dict(engine="chromadb", host="127.0.0.1", port=port, password="")),
        text=True, timeout=120)
    observed = request(read, {"include": ["metadatas", "documents"]})
    print("Final ChromaDB read", observed, flush=True)
    result.check_returncode()
    assert observed["ids"] == []


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with Python assertions enabled")
    with tempfile.TemporaryDirectory() as root, socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
        sock.listen()
        server = subprocess.Popen([
            sys.executable, "-I", "-m", "uvicorn", "chromadb.app:app", "--fd", str(sock.fileno()),
        ], cwd=root, pass_fds=(sock.fileno(),), env=dict(
            PATH=os.defpath, HOME=root, ANONYMIZED_TELEMETRY="False", IS_PERSISTENT="False"))
        sock.close()
        try:
            exercise(server, port)
        finally:
            if server.poll() is None:
                server.terminate()
                try:
                    server.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()
