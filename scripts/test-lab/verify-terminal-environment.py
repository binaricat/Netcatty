"""Compare Electron's SSH client and GPUI windows against the same disposable sshd."""
import argparse
import json
import os
from pathlib import Path
import secrets
import subprocess

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent


def capture(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--electron", type=Path, default=NATIVE.parent / "netcatty")
    parser.add_argument("--image", default="netcatty-gpui-test-host:local")
    args = parser.parse_args()
    container = capture("docker", "run", "-d", "--entrypoint", "sleep",
                        "-p", "127.0.0.1::2201", "-p", "127.0.0.1::2202",
                        args.image, "infinity")
    try:
        password = secrets.token_urlsafe(30)
        capture("docker", "exec", "-i", container, "sh", "-eu", input=f"""
mkdir -p /run/sshd
ssh-keygen -A >/dev/null
if command -v useradd >/dev/null; then useradd -m -s /bin/sh termtest; else adduser -D -s /bin/sh termtest; fi
echo 'termtest:{password}' | chpasswd
for port in 2201 2202; do
    file=/tmp/test-sshd-$port.conf
    cat > "$file" <<CONFIG
Port $port
HostKey /etc/ssh/ssh_host_ed25519_key
PasswordAuthentication yes
PermitRootLogin no
PidFile /tmp/test-sshd-$port.pid
CONFIG
    if [ "$port" = 2201 ]; then echo 'AcceptEnv TERM COLORTERM NCT_TEST_ENV' >> "$file"; fi
    /usr/sbin/sshd -f "$file"
done
""")
        ports = [int(capture("docker", "port", container, str(p)).split(":")[-1]) for p in (2201, 2202)]
        def variables(*pairs):
            return [dict(name=k, value=v) for k, v in pairs]
        host = variables(("TERM", "first"), ("TERM", "host-term"), ("COLORTERM", "host-color"),
                         ("NCT_TEST_ENV", "accepted"))
        cases = [
            dict(name="GLOBAL", port=ports[0], variables=[], single=False),
            dict(name="HOST", port=ports[0], variables=host, single=False),
            dict(name="DENY", port=ports[1], variables=host, single=False),
            dict(name="SINGLE", port=ports[0], variables=host, single=True),
        ]
        env = dict(os.environ, NETCATTY_TERM_PASSWORD=password, NETCATTY_TERM_CASES=json.dumps(cases))
        reference = capture("node", str(HERE / "terminal-environment-reference.cjs"), cwd=args.electron, env=env)
        for case in json.loads(reference):
            print(case["name"], case["result"], flush=True)
        env["NETCATTY_TERM_REFERENCE"] = reference
        subprocess.run(["cargo", "+1.100.1", "test", "-p", "netcatty-gpui", "--features", "ui-tests",
                        "native_ssh_terminal_environment_matches_electron_on_openssh", "--", "--ignored"],
                       check=True, cwd=NATIVE, env=env)
    finally:
        subprocess.run(["docker", "rm", "-f", container], check=True, stdout=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
