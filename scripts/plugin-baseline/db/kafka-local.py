"""Run the GPUI workbench against a fresh single-node Kafka 3.9.0 KRaft broker."""
import argparse
import base64
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import uuid

from kafka import KafkaAdminClient, KafkaConsumer, TopicPartition
from kafka.admin import NewTopic
from kafka.errors import NoBrokersAvailable


def exercise(server, port, electron_copy):
    bootstrap = f"127.0.0.1:{port}"
    for _ in range(60):
        if server.poll() is not None:
            raise RuntimeError("Broker exited")
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=1):
                pass
            admin = KafkaAdminClient(bootstrap_servers=bootstrap, api_version_auto_timeout_ms=1000)
            break
        except (NoBrokersAvailable, ConnectionRefusedError):
            time.sleep(0.25)
    else:
        raise TimeoutError("No broker")

    topic = "gpui_sample"
    try:
        assert not admin.list_topics()
        admin.create_topics([NewTopic(topic, num_partitions=1, replication_factor=1)])
    finally:
        admin.close()
    reader = KafkaConsumer(bootstrap_servers=bootstrap, group_id=None,
                           enable_auto_commit=False, auto_offset_reset="earliest")
    partition = TopicPartition(topic, 0)
    try:
        reader.assign([partition])
        assert reader.end_offsets([partition])[partition] == 0
        result = subprocess.run([
            os.environ["NETCATTY_TEST_BINARY"], "--ignored", "--exact", "--nocapture",
            "--test-threads=1", "shell::plugin_settings_tests::source_live::original_workbench",
        ], input=json.dumps(dict(engine="kafka", host="127.0.0.1", port=port, password="")),
            text=True, timeout=120)
        count = reader.end_offsets([partition])[partition]
        observed = []
        if count:
            reader.seek_to_beginning(partition)
            observed = [(m.offset, m.value.decode()) for m in reader.poll(
                timeout_ms=5000, max_records=2).get(partition, [])]
        print("Independent Kafka read", count, observed, flush=True)
        result.check_returncode()
        assert count == 1 and observed == [(0, '{"event":"已发送","id":17}')]
        if electron_copy:
            parity = Path(__file__).resolve().with_name("kafka-parity.mjs").as_uri()
            script = """const module = await import(process.argv[1]);
const messages = await module.verifyRepairedTransport(Number(process.argv[2]));
console.log(JSON.stringify(messages));"""
            payloads = json.loads(subprocess.check_output(
                ["node", "--import", "tsx", "--input-type=module", "-e", script, parity, str(port)],
                cwd=electron_copy, timeout=60, text=True))
            assert len(set(payloads)) == 3
            assert reader.end_offsets([partition])[partition] == 4
            records = reader.poll(timeout_ms=5000, max_records=3)[partition]
            assert [(m.offset, m.value.decode()) for m in records] == list(enumerate(payloads, 1))
            print("Electron serial and two concurrent batches verified independently")
    finally:
        reader.close()


def run(root, electron_copy):
    with socket.socket() as broker, socket.socket() as controller:
        broker.bind(("127.0.0.1", 0))
        controller.bind(("127.0.0.1", 0))
        port = broker.getsockname()[1]
        control = controller.getsockname()[1]
    config = root / "server.properties"
    config.write_text(f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{control}
listeners=PLAINTEXT://127.0.0.1:{port},CONTROLLER://127.0.0.1:{control}
advertised.listeners=PLAINTEXT://127.0.0.1:{port}
controller.listener.names=CONTROLLER
listener.security.protocol.map=CONTROLLER:PLAINTEXT,PLAINTEXT:PLAINTEXT
inter.broker.listener.name=PLAINTEXT
log.dirs={root}/data
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
auto.create.topics.enable=false
""")
    home = Path(os.environ["KAFKA_HOME"]).resolve()
    assert (home / "libs/kafka_2.13-3.9.0.jar").is_file()
    java = [str(Path(os.environ["JAVA_HOME"]) / "bin/java"), "-Xmx512m", "-cp", str(home / "libs/*")]
    env = dict(HOME=str(root), PATH=os.defpath)
    cluster = base64.urlsafe_b64encode(uuid.uuid4().bytes).decode().rstrip("=")
    subprocess.run(java + ["kafka.tools.StorageTool", "format", "-t", cluster, "-c", str(config)],
                   cwd=root, env=env, timeout=40, check=True)
    server = subprocess.Popen(java + ["kafka.Kafka", str(config)], cwd=root, env=env)
    try:
        exercise(server, port, electron_copy)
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
    parser.add_argument("--electron-copy", type=Path, help="Patched Database source with tsx installed")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work), args.electron_copy)
