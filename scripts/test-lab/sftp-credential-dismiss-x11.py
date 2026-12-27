"""Run a real SFTP credential prompt with an original Electron or GPUI window.

Select NETCATTY_SFTP_CREDENTIAL_CASE=keyboard-interactive, passphrase, or password.
Pass either the native binary or --reference <Electron checkout> <renderer dist>.
"""

from contextlib import contextmanager
from pathlib import Path
import json
import os
import runpy
import secrets
import subprocess
import sys
import tempfile
import time

from native_x11 import native_window, run_private
from sftp_credentials_sidebar import access, history, established

lab = Path(__file__).resolve().parent
ssh = runpy.run_path(str(lab / "remote-copy-x11.py"))
docker = ssh["docker"]
kind = os.environ.get("NETCATTY_SFTP_CREDENTIAL_CASE", "keyboard-interactive")


@contextmanager
def service(directory):
    assert kind in ("password", "passphrase", "keyboard-interactive")
    with ssh["openssh"](log_sftp=True) as (container, port, _, _):
        host = dict(
            id="prompt",
            label="Credential test",
            hostname="127.0.0.1",
            protocol="ssh",
            port=port,
            username="nctclone",
            authMethod="password",
            tags=[],
            identitiesOnly=True,
        )
        if kind == "passphrase":
            key = directory / "encrypted-key"
            subprocess.run(
                [
                    "ssh-keygen",
                    "-q",
                    "-t",
                    "ed25519",
                    "-N",
                    secrets.token_urlsafe(24),
                    "-f",
                    str(key),
                ],
                check=True,
            )
            docker(
                "exec",
                "-i",
                container,
                "sh",
                "-eu",
                "-c",
                "install -d -m 700 -o nctclone -g nctclone /home/nctclone/.ssh && "
                "cat >/home/nctclone/.ssh/authorized_keys && chown nctclone:nctclone /home/nctclone/.ssh/authorized_keys && "
                "chmod 600 /home/nctclone/.ssh/authorized_keys",
                input=key.with_suffix(".pub").read_text(),
            )
            host.update(authMethod="key", identityFilePaths=[str(key)])
        else:
            interactive = kind == "keyboard-interactive"
            if interactive:
                host["authMethod"] = "auto"
            pid = docker("exec", container, "cat", "/run/sshd.pid")
            docker("exec", container, "kill", "-TERM", pid)
            for _ in range(50):
                if docker(
                    "exec",
                    container,
                    "sh",
                    "-c",
                    "test ! -e /run/sshd.pid && echo down || true",
                ):
                    break
                time.sleep(0.03)
            docker(
                "exec",
                container,
                "/usr/sbin/sshd",
                "-E",
                "/tmp/credential-sshd.log",
                "-p",
                "22",
                "-o",
                "UsePAM=" + ("yes" if interactive else "no"),
                "-o",
                "KbdInteractiveAuthentication=" + ("yes" if interactive else "no"),
                "-o",
                "PasswordAuthentication=" + ("no" if interactive else "yes"),
                "-o",
                "AuthenticationMethods=" + kind,
                "-o",
                "LogLevel=VERBOSE",
            )
        yield container, host
        assert not docker(
            "exec", container, "sh", "-c", "ps -C sftp-server -o pid= || true"
        )
        formal_local_sidebar = (
            sys.argv[1:2] == ["--reference"]
            and os.environ.get("NETCATTY_CREDENTIAL_SIDEBAR") == "1"
        )
        if kind == "keyboard-interactive" and not formal_local_sidebar:
            assert "Postponed keyboard-interactive" in docker(
                "exec", container, "cat", "/tmp/credential-sshd.log"
            )


def native(binary, profile):
    with service(profile) as (container, host):
        (profile / "vault.json").write_text(
            json.dumps(
                dict(
                    schemaVersion=1,
                    payload=dict(hosts=[host], keys=[], snippets=[], syncedAt=0),
                )
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(dict(settings=dict(terminalSettings=dict(verifyHostKeys=True))))
        )
        sidebar = os.environ.get("NETCATTY_CREDENTIAL_SIDEBAR") == "1"
        if sidebar:
            (profile / "sftp-transfer-center.json").write_text(
                json.dumps(history(host))
            )
        with native_window(binary) as ui:
            verify = None
            if sidebar:
                verify = access(ui, profile)
            else:
                card = (
                    ui.control("button", host["label"])
                    .get_component_iface()
                    .get_extents(ui.atspi.CoordType.WINDOW)
                )
                ui.open_menu(
                    card.x + card.width // 2, card.y + card.height // 2, "Open SFTP"
                )
                ui.click_control("menu item", "Open SFTP")
            title = "Unlock SSH key" if kind == "passphrase" else "SSH authentication"

            def prompt():
                if ui.find("button", "Add and continue"):
                    ui.click_control("button", "Add and continue")
                return ui.find("dialog", title)

            dialog = ui.wait("original credential prompt", prompt)
            bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            expected_width = {
                "passphrase": 500,
                "keyboard-interactive": 425,
                "password": 440,
            }[kind]
            assert bounds.width == expected_width, (kind, bounds.width, expected_width)
            if kind != "password":
                ui.click(bounds.x + bounds.width - 34, bounds.y + 32)
                time.sleep(0.3)
                assert ui.find("dialog", title), (
                    "Top-right click unexpectedly dismissed the dialog"
                )
            print(kind, "measured", bounds.width, "px", flush=True)
            if kind == "passphrase":
                ui.key("Escape")
                ui.wait(
                    "Escape retired the passphrase prompt",
                    lambda: not ui.find("dialog", title),
                )
            else:
                original_socket = established(docker, container)
                if kind == "keyboard-interactive":
                    assert len(original_socket) == 1
                ui.key("Escape")
                time.sleep(0.45)
                assert ui.find("dialog", title)
                if kind == "keyboard-interactive":
                    assert "Postponed keyboard-interactive" in docker(
                        "exec", container, "cat", "/tmp/credential-sshd.log"
                    )
                    assert established(docker, container) == original_socket
                    ui.click(20, 230)
                    time.sleep(0.45)
                    assert ui.find("dialog", title)
                    assert established(docker, container) == original_socket
                ui.click_control("button", "Cancel")
                ui.wait(
                    "explicit Cancel retired challenge",
                    lambda: not ui.find("dialog", title),
                )
                if kind == "keyboard-interactive":
                    ui.wait(
                        "Cancel closed the original SSH TCP before window close",
                        lambda: not established(docker, container),
                    )
                    print(
                        "PAM kept the original socket after Escape and outside click; Cancel closed it before closing the window",
                        flush=True,
                    )
            if verify:
                verify()
            print(
                kind, "credential prompt dismissed by its expected action", flush=True
            )


if __name__ == "__main__":
    if sys.argv[1:2] == ["--reference"]:
        checkout, dist = (Path(arg).resolve(strict=True) for arg in sys.argv[2:])
        with tempfile.TemporaryDirectory(prefix="netcatty-credential-") as temp:
            with service(Path(temp)) as (container, host):
                saved_hosts = [host]
                sidebar_history = None
                if os.environ.get("NETCATTY_CREDENTIAL_SIDEBAR") == "1":
                    sidebar_history = history(host)
                    saved_hosts.append(
                        dict(
                            id="local-proof",
                            label="Source PTY",
                            hostname="localhost",
                            protocol="local",
                            os="linux",
                            localShell="/bin/bash",
                            localShellArgs=["--noprofile", "--norc"],
                            startupCommand=f"echo $$ > '{temp}/ready'",
                            username="",
                            tags=[],
                        )
                    )
                spec = dict(
                    mode="credential-dismiss",
                    kind=kind,
                    hosts=saved_hosts,
                    history=sidebar_history,
                    marker=str(Path(temp) / "pty-proof"),
                    container=container,
                )
                subprocess.run(
                    [
                        "dbus-run-session",
                        "--",
                        "xvfb-run",
                        "-a",
                        "-s",
                        "-screen 0 1440x1000x24",
                        "node",
                        str(lab / "session-window-reference.cjs"),
                        str(checkout),
                        str(dist),
                    ],
                    check=True,
                    env={**os.environ, "NETCATTY_SFTP_SIDEBAR_SPEC": json.dumps(spec)},
                )
    else:
        run_private(
            native, "Pass the GPUI binary, or --reference <checkout> <renderer dist>."
        )
