"""Exercise declared hop protocols via the official Electron renderer and two isolated SSH servers."""
import importlib.util
from contextlib import contextmanager
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys

lab = Path(__file__).resolve().parent
shared = Path(os.environ.get("NETCATTY_TEST_LAB", lab))
sys.path.insert(0, str(shared))
spec = importlib.util.spec_from_file_location("ssh_fixture", shared / "remote-copy-x11.py")
ssh = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ssh)

def host(host_id, address, port, password):
    return {"id":host_id, "label":host_id, "hostname":address, "port":port, "protocol":"ssh",
            "username":"nctclone", "password":password, "authMethod":"password", "os":"linux", "tags":[]}

@contextmanager
def fixture():
    network = "netcatty-jump-" + secrets.token_hex(6)
    ssh.docker("network","create","--internal",network)
    try:
        with ssh.openssh() as (jump, port, _, first), ssh.openssh() as (target, _, _, second):
            ssh.docker("network","connect",network,jump)
            ssh.docker("network","connect","--alias","guard-target",network,target)
            address = json.loads(ssh.docker("inspect",jump))[0]["NetworkSettings"]["Networks"][network]["IPAddress"]
            yield jump, target, address, host("jump","127.0.0.1",port,first), host("target","guard-target",22,second)
    finally:
        ssh.docker("network","rm",network)

def main(source):
    with fixture() as (jump, target, address, jump_host, target_host):
        env = dict(os.environ, NETCATTY_JUMP_LAB=json.dumps([jump,target]), NETCATTY_JUMP_IP=address,
                   NETCATTY_CWD_FIXTURE=json.dumps({"bastion":jump_host,"target":target_host}))
        subprocess.run(["xvfb-run","-a","node",str(lab/"restore-cwd-reference.cjs"),source],env=env,check=True)

if __name__ == "__main__":
    main(sys.argv[1])
