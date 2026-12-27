"""Exercise the native terminal against an ephemeral loopback OpenSSH/PAM host."""
import json
import os
from pathlib import Path
import secrets
import subprocess
import sys
import tempfile
import time


def run(*args, **options):
    return subprocess.run(args, check=True, text=True, **options)


def main():
    repo = Path(__file__).resolve().parents[2]
    build = subprocess.run(["cargo", "+1.100.1", "test", "-p", "netcatty-gpui", "--features",
                            "ui-tests", "--no-run", "--message-format=json"],
                           cwd=repo, text=True, stdout=subprocess.PIPE)
    if build.returncode:
        for line in build.stdout.splitlines():
            message=json.loads(line).get("message", {})
            if message.get("level")=="error":
                print(message.get("rendered",message.get("message")),file=sys.stderr)
        build.check_returncode()
    binary = next(a["executable"] for line in build.stdout.splitlines() if
                  (a := json.loads(line)).get("target", {}).get("name") == "netcatty-gpui"
                  and a.get("profile", {}).get("test") and a.get("executable"))
    run(binary, "password_assist_settings_select_all_three_modes_and_reopen_without_resetting_picker",
        "--nocapture", cwd=repo)
    password = secrets.token_urlsafe(24)
    alternate = secrets.token_urlsafe(24)
    # The optional Debian test image must contain sshd, PAM su and useradd.
    image = os.environ.get("NETCATTY_SU_TEST_IMAGE", "netcatty-et-recheck:fixture")
    with tempfile.TemporaryDirectory(prefix="nct-password-assist-") as profile:
        cid = run("docker", "run", "--rm", "-d", "-p", "127.0.0.1::22", "--entrypoint",
                  "sleep", image, "300", stdout=subprocess.PIPE).stdout.strip()
        try:
            run("docker", "exec", cid, "sh", "-ec",
                "id testuser >/dev/null 2>&1 || useradd -m -s /bin/bash testuser; "
                "id suonly >/dev/null 2>&1 || useradd -m -s /bin/bash suonly; "
                "mkdir -p /run/sshd; ssh-keygen -A >/dev/null")
            run("docker", "exec", "-i", cid, "chpasswd", input=f"testuser:{password}\nsuonly:{alternate}\n")
            sudo = subprocess.run(["docker", "exec", cid, "sh", "-ec",
                "command -v sudo >/dev/null || DEBIAN_FRONTEND=noninteractive apt-get "
                "-o Acquire::Retries=0 -o Acquire::http::Timeout=8 -y install sudo >/dev/null"],
                capture_output=True,timeout=75).returncode == 0
            if sudo:
                run("docker","exec",cid,"sh","-ec","umask 027; "
                    "echo 'testuser ALL=(suonly) /usr/bin/id -un' > /etc/sudoers.d/nct-su-test; "
                    "chmod 0440 /etc/sudoers.d/nct-su-test; visudo -cf /etc/sudoers.d/nct-su-test")
            else:
                print("sudo is unavailable in this fixture; running real su only.",flush=True)
            run("docker", "exec", "-d", cid, "/usr/sbin/sshd", "-D", "-e",
                "-o", "PasswordAuthentication=yes", "-o", "PermitRootLogin=no")
            port = run("docker", "port", cid, "22/tcp", stdout=subprocess.PIPE).stdout.strip().rsplit(":", 1)[1]
            import socket
            stop = time.monotonic() + 5
            while True:
                try:
                    with socket.create_connection(("127.0.0.1", int(port)), timeout=1) as connection:
                        if connection.recv(32).startswith(b"SSH-"): break
                except OSError:
                    pass
                if time.monotonic() > stop: raise RuntimeError("isolated SSH daemon did not start")
                time.sleep(0.05)
            run(binary, "group_form_credentials_authenticate_a_saved_child_on_real_openssh",
                "--ignored", "--nocapture", cwd=repo,
                env={**os.environ, "NETCATTY_SU_TEST_PORT": port, "NETCATTY_SU_TEST_PASSWORD": password,
                     "NETCATTY_DATA_DIR": profile})
            run(binary, "saved_host_password_is_used_only_after_manual_confirmation_on_real_su",
                "--ignored", "--nocapture", cwd=repo,
                env={**os.environ, "NETCATTY_SU_TEST_PORT": port, "NETCATTY_SU_TEST_SUDO": str(int(sudo)),
                     "NETCATTY_SU_TEST_PASSWORD": password, "NETCATTY_SU_SECOND_PASSWORD": alternate, "NETCATTY_DATA_DIR": profile})
        finally:
            run("docker", "stop", "-t", "0", cid, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
