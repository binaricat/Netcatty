"""Network faults injected after a real editor's first failed save and before its retry."""

import json
import os
import secrets
import subprocess
import time


def enable_verification(ui, settings_file):
    main = ui.window

    def frames():
        return subprocess.run(
            [
                "xdotool",
                "search",
                "--all",
                "--onlyvisible",
                "--pid",
                str(ui.process.pid),
                "--name",
                "Settings",
            ],
            capture_output=True,
            text=True,
        ).stdout.split()

    ui.key("ctrl+comma")
    ui.window = ui.wait("native Settings window", lambda: next(iter(frames()), None))
    ui.xdo("windowfocus", "--sync", ui.window)
    ui.control("frame", "netcatty Settings")
    ui.click(83, 84)
    search = ui.control("entry", "Search settings…")
    label = "Automatically reconnect SSH sessions"
    ui.type_text(label)
    ui.wait(
        "terminal connection search",
        lambda: ui.atspi.Text.get_text(search, 0, -1) == label,
    )
    ui.key("Return")
    # Verify SSH host keys precedes the labeled reconnect switch in the same group.
    rect = lambda n: n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    anchor = lambda: rect(ui.control("toggle button", label))

    def reveal():
        r = anchor()
        if 160 < r.y < 610:
            return r
        ui.xdo(
            "mousemove",
            "--window",
            ui.window,
            700,
            500,
            "click",
            "--repeat",
            3,
            "--delay",
            25,
            5 if r.y > 610 else 4,
        )

    ui.wait("terminal connection switches visible", reveal)
    time.sleep(0.3)
    r = anchor()
    print("Verify SSH host keys above reconnect switch", r.x, r.y, flush=True)
    # The verification row's description wraps with the window width.
    for dy in (52, 62, 72, 82, 92):
        ui.click(r.x + r.width // 2, r.y + r.height // 2 - dy)
        time.sleep(0.18)
        if json.loads(settings_file.read_text())["settings"]["terminalSettings"][
            "verifyHostKeys"
        ]:
            break
    ui.wait(
        "verified setting persisted true",
        lambda: json.loads(settings_file.read_text())["settings"]["terminalSettings"][
            "verifyHostKeys"
        ],
    )
    ui.request_close()
    ui.wait("Settings closed", lambda: not frames())
    ui.window = main
    ui.xdo("windowfocus", "--sync", main)
    print("Enabled SSH host-key verification after opening the documents", flush=True)


def retry_fault(
    ui,
    operation,
    docker,
    hosts,
    fingerprints,
    containers,
    disk,
    document,
    focus,
    settings_file,
):
    """Return True when this mode closes the owner and there is no subsequent write."""
    if not operation:
        return False
    c = containers[0]

    def command(*args):
        return docker("exec", c, *args)

    def key_prompt():
        ui.control("label", "127.0.0.1:" + str(hosts[0]["port"]))
        ui.wait(
            "key displayed belongs to A",
            lambda: any(
                n.get_role_name() == "label"
                and n.get_name().removeprefix("SHA256:")
                == fingerprints[0].removeprefix("SHA256:")
                for n in ui.elements()
            ),
        )

    def sockets(state):
        lines = command("sh", "-c", "cat /proc/net/tcp /proc/net/tcp6").splitlines()
        return sum(
            len(parts) > 4 and parts[1].endswith(":0016") and parts[3] == state
            for line in lines
            if (parts := line.split())
        )

    if operation == "close-pending":
        pid = command("cat", "/run/sshd.pid")
        # Check the count in Python, keeping shell quoting out of the endpoint and state test.
        before = command("cat", "/tmp/remote-copy-sshd.log").count("Accepted password")
        command("kill", "-STOP", pid)
        try:
            baseline = sockets("01")
            ui.key("ctrl+s")
            ui.wait(
                "A's SSH TCP request waiting for banner",
                lambda: sockets("01") > baseline,
            )
            ui.key("ctrl+2")
            label = hosts[0]["label"]
            tab = ui.control("page tab", label)
            r = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(r.x + r.width // 2, r.y + r.height // 2, 2)
            ui.control(
                "dialog", "endpoint-proof.txt has unsaved changes. Save before closing?"
            )
            left = (
                ui.control("button", "Cancel")
                .get_component_iface()
                .get_extents(ui.atspi.CoordType.WINDOW)
            )
            right = (
                ui.control("button", "Save and close")
                .get_component_iface()
                .get_extents(ui.atspi.CoordType.WINDOW)
            )
            ui.click((left.x + left.width + right.x) // 2, left.y + left.height // 2)
            ui.wait(
                "A's source tab removed while banner still parked",
                lambda: not ui.find("page tab", label),
            )
        finally:
            command("kill", "-CONT", pid)
        time.sleep(1.3)
        assert (
            command("cat", "/tmp/remote-copy-sshd.log").count("Accepted password")
            == before
        )
        assert not command("sh", "-c", "ps -C sftp-server -o pid= || true")
        assert not ui.find("button", "Add and continue") and not ui.find(
            "dialog", "SSH authentication"
        )
        assert disk(c) == "ORIGINAL-A" and disk(containers[1]) == "DRAFT-B"
        print(
            "Closed A during its SSH banner; no authenticated SSH login, SFTP worker, credential dialog or write after resume",
            flush=True,
        )
        return True
    if operation == "unavailable":
        pid = command("cat", "/run/sshd.pid")
        command("kill", "-TERM", pid)
        try:
            ui.wait(
                "A listener retired",
                lambda: sockets("0A") == 0,
            )
            ui.key("ctrl+s")

            def error():
                return next(
                    (
                        n.get_name()
                        for n in ui.elements()
                        if n.get_role_name() in ("alert", "status bar")
                        and any(
                            word in n.get_name().lower()
                            for word in (
                                "refused",
                                "reset",
                                "unexpected eof",
                                "connect error",
                                "connection closed",
                                "early eof",
                                "failed to read",
                                "failed to fill",
                                "disconnected during",
                                "connection aborted",
                                "remote host",
                            )
                        )
                    ),
                    None,
                )

            status = ui.wait(
                "fresh dial to unavailable original endpoint refused", error
            )
            assert (
                document("DRAFT-A")
                and disk(c) == "ORIGINAL-A"
                and disk(containers[1]) == "DRAFT-B"
            )
            print(
                "Unavailable original A preserved draft and both servers",
                status,
                flush=True,
            )
        finally:
            command(
                "/usr/sbin/sshd",
                "-E",
                "/tmp/remote-copy-sshd.log",
                "-p",
                "22",
                "-p",
                "2222",
                "-o",
                "PasswordAuthentication=yes",
                "-o",
                "LogLevel=VERBOSE",
            )
        focus("DRAFT-A")
    elif operation == "credentials":
        password = secrets.token_urlsafe(24)
        docker("exec", "-i", c, "chpasswd", input="nctclone:" + password + "\n")
        ui.key("ctrl+s")
        ui.control("dialog", "SSH authentication")
        # The SFTP challenge answers only this handshake and has no remember-password control.
        assert not any(
            "save password" in n.get_name().lower()
            or "remember password" in n.get_name().lower()
            for n in ui.elements()
        )
        # The credentials dialog's footer buttons currently have no AT-SPI names.
        dialog = ui.control("dialog", "SSH authentication")
        bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(bounds.x + bounds.width - 133, bounds.y + bounds.height - 31)
        ui.wait(
            "cancelling authentication retained old draft",
            lambda: document("DRAFT-A")
            and ui.find("dialog", "SSH authentication") is None,
        )
        assert disk(c) == "ORIGINAL-A" and disk(containers[1]) == "DRAFT-B"
        focus("DRAFT-A")
        ui.key("ctrl+s")
        ui.control("dialog", "SSH authentication")
        ui.type_text(password)
        ui.key("Return")
        ui.wait(
            "A accepted its new password and saved the old file",
            lambda: disk(c) == "DRAFT-A",
        )
        persisted = json.loads(settings_file.with_name("vault.json").read_text())[
            "payload"
        ]["hosts"]
        old_host = next(h for h in persisted if h["id"] == hosts[0]["id"])
        assert old_host["port"] == hosts[1]["port"] and not old_host.get("password")
        assert password not in settings_file.with_name("vault.json").read_text()
        print(
            "Source A requested its credentials. Cancel retained both remote files and draft; a new password authenticated only to A and was not saved into the Vault record now at B.",
            flush=True,
        )
    elif operation == "reverify":
        ui.key("ctrl+s")
        key_prompt()
        ui.click_control("button", "Close")
        ui.wait(
            "host key rejection returned to original draft",
            lambda: document("DRAFT-A")
            and ui.find("button", "Add and continue") is None,
        )
        assert disk(c) == "ORIGINAL-A" and disk(containers[1]) == "DRAFT-B"
        assert not json.loads(settings_file.with_name("vault.json").read_text())[
            "payload"
        ].get("knownHosts")
        focus("DRAFT-A")
        ui.key("ctrl+s")
        key_prompt()
        save_trust = os.environ.get("NETCATTY_EDITOR_SAVE_HOST_KEY") == "1"
        ui.click_control("button", "Add and continue" if save_trust else "Continue")
        ui.wait("approval sent A's draft only to old A", lambda: disk(c) == "DRAFT-A")
        known = json.loads(settings_file.with_name("vault.json").read_text())[
            "payload"
        ].get("knownHosts", [])
        if save_trust:
            assert [
                (h["port"], h["fingerprint"].removeprefix("SHA256:")) for h in known
            ] == [(hosts[0]["port"], fingerprints[0].removeprefix("SHA256:"))], known
        else:
            assert not known, known
        print(
            "Old saved editor verified correct A port and fingerprint after enabling verification. Reject retained draft; "
            + (
                "Add and continue persisted only A's key."
                if save_trust
                else "Continue once kept Known Hosts empty."
            ),
            flush=True,
        )
    return False
