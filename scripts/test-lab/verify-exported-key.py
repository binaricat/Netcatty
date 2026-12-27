"""Exercise the native key export window against a disposable OpenSSH home."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
from socket import create_connection
from time import monotonic, sleep

ROOT = Path(__file__).resolve().parents[2]
TEST = "shell::key_export::tests::exported_key_window_writes_selected_remote_file_and_attaches_the_saved_key"


def main():
    cli=argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--test-binary", type=Path, help="use an already built native test executable")
    selected=cli.parse_args().test_binary
    with tempfile.TemporaryDirectory(prefix="nct-export-fixture-") as directory:
        fixture = Path(directory)
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", fixture / "bootstrap"], check=True)
        if selected is None:
            args = ["cargo", "+1.100.1", "test", "--locked", "-p", "netcatty-gpui", "--features", "ui-tests",
                    "--no-run", "--message-format=json-render-diagnostics"]
            output = subprocess.check_output(args, cwd=ROOT, text=True)
            binary = next(m["executable"] for m in map(json.loads, output.splitlines())
                          if m.get("executable") and m["target"]["name"] == "netcatty-gpui")
        else:
            binary=selected.resolve(strict=True)
        setup = ("mkdir -p /run/sshd /home/testuser/.ssh && cp /tmp/nct-bootstrap.pub /home/testuser/.ssh/authorized_keys "
                 "&& chown -R testuser:testuser /home/testuser/.ssh && chmod 700 /home/testuser/.ssh "
                 "&& chmod 600 /home/testuser/.ssh/authorized_keys && ssh-keygen -A "
                 "&& exec /usr/sbin/sshd -D -e -h /etc/ssh/ssh_host_ed25519_key")
        container = subprocess.check_output([
            "docker","run","--rm","-d","-p","127.0.0.1::22","-v",f"{fixture}/bootstrap.pub:/tmp/nct-bootstrap.pub:ro",
            "--entrypoint","/bin/sh",os.environ.get("NETCATTY_TEST_SSH_IMAGE", "netcatty-gpui-test-host:local"),
            "-ec",setup],text=True).strip()
        try:
            port = int(subprocess.check_output(["docker","port",container,"22/tcp"],text=True).strip().rsplit(":",1)[1])
            (fixture / "settings.json").write_text(json.dumps({"port":port}))
            (fixture / "server.pub").write_bytes(subprocess.check_output(["docker","exec",container,"cat","/etc/ssh/ssh_host_ed25519_key.pub"]))
            deadline = monotonic() + 12
            while monotonic() < deadline:
                try:
                    with create_connection(("127.0.0.1",port), timeout=1) as conn:
                        if conn.recv(255).startswith(b"SSH-"):
                            break
                except OSError:
                    pass
                sleep(0.1)
            else:
                raise RuntimeError("fixture SSH daemon did not start")
            result = subprocess.check_output([binary,"--exact",TEST,"--ignored","--nocapture"], cwd=ROOT,
                text=True, env=dict(os.environ,NETCATTY_KEY_EXPORT_FIXTURE=directory))
            assert "1 passed; 0 failed" in result, result
            remote = subprocess.check_output(["docker","exec",container,"cat","/home/testuser/Export 春/chosen key"])
            assert remote == (fixture / "expected.pub").read_bytes().strip()+b"\n"
            custom = subprocess.check_output(["docker","exec",container,"cat","/home/testuser/Export 春/owner's choice"])
            assert custom == remote
            marker = subprocess.check_output(["docker","exec",container,"cat","/home/testuser/export-marker"])
            assert marker == b"custom ran"
            original = subprocess.check_output(["docker","exec",container,"cat","/home/testuser/.ssh/authorized_keys"])
            assert original == (fixture / "bootstrap.pub").read_bytes()
            print(result.strip())
            print("Verified the remote file, original login file, and reopened local host.")
        finally:
            subprocess.run(["docker","rm","-f",container],check=True,stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
