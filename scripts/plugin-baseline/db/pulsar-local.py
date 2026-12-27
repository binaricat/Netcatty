"""Exercise V1 Pulsar and generic MQ against a disposable Pulsar 3.3.4 broker."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


def ports():
    sockets = [socket.socket() for _ in range(3)]
    try:
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in sockets]
    finally:
        for sock in sockets:
            sock.close()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def exercise(server, root, port, engines):
    base = f"http://127.0.0.1:{port}/admin/v2/"
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)

    def request(path):
        if server.poll() is not None:
            raise RuntimeError("Pulsar stopped unexpectedly")
        with client.open(base + path, timeout=5) as response:
            return response.read().decode(), response.headers

    for _ in range(180):
        try:
            if "public" in json.loads(request("tenants")[0]) and "public/default" in json.loads(
                    request("namespaces/public")[0]):
                break
        except (urllib.error.URLError, TimeoutError):
            pass
        time.sleep(0.3)
    else:
        raise TimeoutError("Pulsar public/default not ready")

    namespace = "persistent/public/default"
    topic = namespace + "/gpui_sample"
    for engine in engines:
        signals = root / engine
        signals.mkdir()
        assert json.loads(request(namespace)[0]) == []
        config = dict(engine=engine, host="127.0.0.1", port=port, password="", pulsarObserver=True)
        command = [os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact", "--nocapture",
                   "--test-threads=1", "shell::plugin_settings_tests::source_live::original_workbench"]
        with subprocess.Popen(command, stdin=subprocess.PIPE, text=True,
                              env=dict(os.environ, NETCATTY_PULSAR_SIGNALS=str(signals))) as ui:
            try:
                ui.stdin.write(json.dumps(config))
                ui.stdin.close()
                for _ in range(900):
                    if ui.poll() is not None:
                        topics = json.loads(request(namespace)[0])
                        if "persistent://public/default/gpui_sample" in topics:
                            print("Unfinished topic, messages in", json.loads(request(topic + "/internalStats")[0])["numberOfEntries"])
                        raise RuntimeError(f"{engine} exited before receipt")
                    if (signals / "received").is_file():
                        break
                    time.sleep(0.1)
                else:
                    raise TimeoutError(f"{engine} receipt")
                # REST publication goes directly to the managed ledger, bypassing the
                # native producer counter. Count persisted entries on this new topic.
                stats = json.loads(request(topic + "/internalStats")[0])
                print("ledger", stats["numberOfEntries"], stats["lastConfirmedEntry"], flush=True)
                assert stats["numberOfEntries"] == 1, stats["numberOfEntries"]
                payload, headers = request(topic + "/examinemessage?initialPosition=latest&messagePosition=1")
                assert payload == '{"event":"已发送","id":17}', payload
                assert headers["X-Pulsar-Message-ID"] == stats["lastConfirmedEntry"]
                assert headers["X-Pulsar-partition-key"] == "gpui_sample", headers
                print(engine, "independent read", headers["X-Pulsar-Message-ID"], payload, flush=True)
                (signals / "verified").touch()
                if ui.wait(timeout=60) != 0:
                    raise RuntimeError(f"{engine} workbench failed")
            finally:
                if ui.poll() is None:
                    ui.kill()
        assert json.loads(request(namespace)[0]) == []
        print(engine, "topic removal confirmed", flush=True)


def run(root, engines):
    home = Path(os.environ["PULSAR_HOME"]).resolve()
    assert (home / "lib/org.apache.pulsar-pulsar-broker-3.3.4.jar").is_file()
    http, broker, bookie = ports()
    conf = root / "standalone.conf"
    overrides = dict(bindAddress="127.0.0.1", advertisedAddress="127.0.0.1",
                     webServicePort=http, brokerServicePort=broker, allowLoopback="true",
                     listeningInterface="lo0" if os.uname().sysname == "Darwin" else "lo",
                     functionsWorkerEnabled="false", webSocketServiceEnabled="false",
                     numIOThreads=2, numOrderedExecutorThreads=2, numExecutorThreadPoolSize=4)
    lines = (home / "conf/standalone.conf").read_text().splitlines()
    settings = [line for line in lines if line.partition("=")[0].strip() not in overrides]
    settings.extend(f"{key}={value}" for key, value in overrides.items())
    conf.write_text("\n".join(settings) + "\n")
    java = Path(os.environ["JAVA_HOME"]).resolve() / "bin/java"
    cmd = [str(java), "-Xmx512m", "-XX:MaxDirectMemorySize=512m", "-XX:ActiveProcessorCount=4",
           "-Djava.net.preferIPv4Stack=true", "-Djava.io.tmpdir=" + str(root),
           "--add-exports=java.management/sun.management=ALL-UNNAMED",
           "--add-opens=java.base/java.nio=ALL-UNNAMED", "--add-opens=java.base/sun.nio.ch=ALL-UNNAMED",
           "-cp", str(home / "lib/*"), "org.apache.pulsar.PulsarStandaloneStarter",
           "-c", str(conf), "--no-functions-worker", "--no-stream-storage", "--bookkeeper-port", str(bookie)]
    server = subprocess.Popen(cmd, cwd=root, env=dict(HOME=str(root), PATH=os.defpath))
    try:
        exercise(server, root, http, engines)
    finally:
        if server.poll() is None:
            server.terminate()
            try:
                server.wait(timeout=15)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with Python assertions enabled")
    parser = argparse.ArgumentParser()
    parser.add_argument("--engine", choices=["pulsar", "mq"], help="Run a single workbench")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        run(Path(directory), [args.engine] if args.engine else ["pulsar", "mq"])
