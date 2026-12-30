"""Run terminal tool routing with an isolated SSH daemon and a plaintext Telnet session."""

from contextlib import contextmanager, closing
from pathlib import Path
import json, os, runpy, socketserver, subprocess, sys, tempfile, threading

LAB = Path(__file__).resolve().parent
fixture = runpy.run_path(str(LAB / "remote-copy-x11.py"))


Device = runpy.run_path(str(LAB / "protocol-login-x11.py"))["Device"]


@contextmanager
def endpoints(temp):
    class Telnet(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.sendall(b"telnet test\r\n")
            while data := self.request.recv(1024):
                with (temp / "telnet").open("ab") as f:
                    f.write(data)

    with (
        closing(Device("serial", "tools", {})) as serial,
        socketserver.ThreadingTCPServer(("127.0.0.1", 0), Telnet) as service,
        fixture["openssh"](log_sftp=True) as (container, port, other, password),
    ):
        service.daemon_threads = True
        threading.Thread(target=service.serve_forever, daemon=True).start()
        common = dict(
            hostname="127.0.0.1",
            username="nctclone",
            authMethod="password",
            password=password,
            port=port,
            tags=[],
            autoOpenSftpPanel=False,
        )
        hosts = [
            dict(common, id="tools-ssh", label="Tools SSH", protocol="ssh"),
            dict(
                common,
                id="tools-telnet",
                label="Tools Telnet",
                protocol="telnet",
                telnetPort=service.server_address[1],
            ),
            dict(
                id="tools-local",
                hostname="localhost",
                label="Tools local",
                localStartDir=str(temp),
                username="",
                protocol="local",
                localShell="/bin/bash",
                localShellArgs=["--noprofile", "--norc"],
                tags=[],
            ),
        ]
        serial.host.pop("startupCommand", None)
        hosts.append(serial.host)
        fixture["docker"](
            "exec",
            "-u",
            "nctclone",
            container,
            "sh",
            "-ec",
            "cd && touch only-on-remote",
        )
        try:
            yield dict(
                mode="terminal-tools",
                serialCase=os.environ.get("NETCATTY_TOOLS_SERIAL") == "1",
                mixed=os.environ.get("NETCATTY_TOOLS_MIXED") == "1",
                hosts=hosts,
                container=container,
                marker=str(temp / "only-on-local-pty"),
                telnet=str(temp / "telnet"),
            )
            if os.environ.get("NETCATTY_TOOLS_SERIAL") == "1":
                assert b"serial-physical" in serial.received, (
                    "serial peer did not receive typed text"
                )
                print("PTY peer received physical serial input", flush=True)
        finally:
            service.shutdown()


if __name__ == "__main__":
    with (
        tempfile.TemporaryDirectory(prefix="tools-service-") as path,
        tempfile.TemporaryDirectory(
            prefix="netcatty-tools-local-", dir=Path.home()
        ) as local_marker,
        endpoints(Path(path)) as spec,
    ):
        spec["homeMarker"] = Path(local_marker).name
        subprocess.run(
            [
                "dbus-run-session",
                "--",
                "xvfb-run",
                "-a",
                "-s",
                "-screen 0 1440x1000x24",
                "node",
                str(LAB / "session-window-reference.cjs"),
                *sys.argv[1:],
            ],
            check=True,
            env={**os.environ, "NETCATTY_SFTP_SIDEBAR_SPEC": json.dumps(spec)},
        )
