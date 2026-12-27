"""Exercise the original Consul Health and Sessions tabs against a local dev agent."""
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
    sockets = [socket.socket() for _ in range(4)]
    try:
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in sockets]
    finally:
        for sock in sockets:
            sock.close()


def exercise(agent, port, signals, community_kv):
    base = f"http://127.0.0.1:{port}/v1/"
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def request(route, data=None):
        if agent.poll() is not None:
            raise RuntimeError("Consul exited unexpectedly")
        req = urllib.request.Request(base + route)
        if data is not None:
            req.method = "PUT"
            req.data = json.dumps(data).encode()
            req.add_header("Content-Type", "application/json")
        with client.open(req, timeout=3) as response:
            return json.loads(response.read() or b"null")

    for _ in range(100):
        try:
            if request("status/leader"):
                break
        except urllib.error.URLError:
            pass
        time.sleep(0.1)
    else:
        raise RuntimeError("No local Consul leader")

    assert request("agent/self")["Config"]["NodeName"] == "gpui-fixture"
    try:
        request("kv/?keys&ns=default")
    except urllib.error.HTTPError as error:
        message = error.read().decode()
        assert error.code == 400 and "namespace" in message.lower(), (error.code, message)
        print("Community KV control", error.code, message, flush=True)
    else:
        raise AssertionError("Unexpected support for namespaces")

    request("agent/check/register", {"ID": "gpui-health", "Name": "gpui-health", "TTL": "5m"})
    def update(status, output):
        request("agent/check/update/gpui-health", {"Status": status, "Output": output})
        for _ in range(100):
            if any(c["CheckID"] == "gpui-health" and c["Output"] == output
                   for c in request("health/state/" + status)):
                return
            time.sleep(0.1)
        raise RuntimeError("Fixture check missing")

    update("warning", "检查中")
    session = request("session/create", {"Name": "gpui-disposable", "Behavior": "release"})["ID"]
    assert [s["ID"] for s in request("session/list")] == [session]
    config = dict(engine="consul", host="127.0.0.1", port=port, password="", consulSession=session)
    config["communityKv"] = community_kv
    command = [
        os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact", "--nocapture",
        "--test-threads=1", "shell::plugin_settings_tests::source_live::original_workbench",
    ]
    with subprocess.Popen(command, stdin=subprocess.PIPE, text=True,
                          env=dict(os.environ, NETCATTY_CONSUL_SIGNALS=str(signals))) as ui:
        try:
            ui.stdin.write(json.dumps(config))
            ui.stdin.close()
            if community_kv:
                for phase, expected in [("created", "before"), ("edited", "已编辑"), ("deleted", None)]:
                    for _ in range(600):
                        if ui.poll() is not None:
                            raise RuntimeError(f"Workbench exited before {phase}")
                        if (signals / phase).is_file():
                            break
                        time.sleep(0.1)
                    else:
                        raise TimeoutError(phase)
                    try:
                        with client.open(base + "kv/gpui_sample?raw", timeout=3) as response:
                            actual = response.read().decode()
                    except urllib.error.HTTPError as error:
                        if error.code != 404:
                            raise
                        actual = None
                    assert actual == expected, (phase, actual)
                    print("Independent Consul KV check", phase, flush=True)
                    (signals / (phase + "-verified")).touch()
            for _ in range(600):
                if ui.poll() is not None:
                    raise RuntimeError("Workbench exited before showing the check")
                if (signals / "warning-visible").is_file():
                    break
                time.sleep(0.1)
            else:
                raise TimeoutError("Workbench did not show the check")
            update("critical", "服务不可用")
            (signals / "critical-ready").touch()
            if ui.wait(timeout=90) != 0:
                raise RuntimeError("Workbench failed")
        finally:
            if ui.poll() is None:
                ui.kill()
    assert request("session/list") == []
    print("Consul confirmed fixture session removal")


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Run with Python assertions enabled")
    parser = argparse.ArgumentParser()
    parser.add_argument("--community-kv", action="store_true", help="require KV and Services support")
    args = parser.parse_args()
    http, server, lan, wan = ports()
    with tempfile.TemporaryDirectory() as root:
        config = Path(root) / "agent.json"
        config.write_text(json.dumps(dict(disable_update_check=True, disable_host_node_id=True,
            ports=dict(http=http, server=server, serf_lan=lan, serf_wan=wan, dns=-1,
                       grpc=-1, grpc_tls=-1, https=-1))))
        agent = subprocess.Popen([os.environ["NETCATTY_CONSUL_BIN"], "agent", "-dev",
            "-config-file=" + str(config), "-node=gpui-fixture", "-bind=127.0.0.1",
            "-client=127.0.0.1", "-log-level=error"], cwd=root)
        try:
            exercise(agent, http, Path(root), args.community_kv)
        finally:
            if agent.poll() is None:
                agent.terminate()
                try:
                    agent.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    agent.kill()
                    agent.wait()
