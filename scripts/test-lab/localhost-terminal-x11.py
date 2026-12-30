"""Check localhost terminal launches and SSH endpoint actions from a GPUI window."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import runpy
import shlex
import socket
import subprocess
import sys
import tempfile
import threading
import time

from native_x11 import native_window, run_private


SSH = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
SEARCH = "Search hosts, open tabs, ssh user@host:port, or commands..."
NAME = "Loopback shell"
VAULT = "Vaults"
DROP_LOCAL = "Explicit local drop"
DROP_CONTENTS = "GTK dropped this file into the selected PTY\n"


def drop_fixture(root):
    source = root / "drop file.txt"
    source.write_text(DROP_CONTENTS)
    destination = root / "received files"
    destination.mkdir()
    tools = root / "fixture-bin"
    tools.mkdir()
    receipt = root / "rz-receipt"
    local = root / "local-path-receipt"
    local_ready = root / "local-ready"
    raw_ready = root / "raw-ready"
    raw_receipt = root / "raw-receipt"
    raw_probe = root / "read-foreground.py"
    raw_probe.write_text(
        "import os, select, sys, termios, tty\n"
        "from pathlib import Path\n"
        "settings = termios.tcgetattr(0)\n"
        "try:\n"
        "    tty.setraw(0)\n"
        "    Path(sys.argv[1]).touch()\n"
        "    data = os.read(0, 4096) if select.select([0], [], [], 15)[0] else b''\n"
        "    while data and select.select([0], [], [], 0.4)[0]:\n"
        "        data += os.read(0, 4096)\n"
        "    Path(sys.argv[2]).write_bytes(data)\n"
        "finally:\n"
        "    termios.tcsetattr(0, termios.TCSANOW, settings)\n"
    )
    raw_command = shlex.join(["/usr/bin/python3", str(raw_probe), str(raw_ready), str(raw_receipt)])
    ready = root / "drop-ready"
    commands = root / "drop-command-trace"
    rz = Path(os.environ["NETCATTY_TEST_RZ_CLIENT"]).resolve(strict=True)
    wrapper = tools / "rz"
    wrapper.write_text("#!/bin/sh\nprintf '%s\\n' \"$(tty)\" > " + shlex.quote(str(receipt))
                       + "\nexec " + shlex.quote(str(rz)) + ' "$@"\n')
    wrapper.chmod(0o700)
    setup = ("cd " + shlex.quote(str(destination)) + "; sh(){ PATH="
             + shlex.quote(str(tools) + os.pathsep) + '"$PATH" /bin/sh -c "$2"; }; '
             + "trap " + shlex.quote('printf "%s\\n" "$BASH_COMMAND" >> ' + shlex.quote(str(commands)))
             + " DEBUG; touch " + shlex.quote(str(ready)))
    return dict(source=str(source), output=str(destination / source.name), ready=str(ready),
                receipt=str(receipt), local=str(local), localReady=str(local_ready),
                rawCommand=raw_command, rawReady=str(raw_ready), rawReceipt=str(raw_receipt),
                commands=str(commands), setup=setup, contents=DROP_CONTENTS)


@contextmanager
def ssh_fixture(root, mode, **options):
    if mode != "drop":
        with SSH["openssh"](**options) as values:
            yield (*values, None)
        return

    report = root / "ssh-dials"
    report.touch()
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(.1)
        stop = threading.Event()

        def monitor():
            while not stop.is_set():
                try:
                    connection, peer = listener.accept()
                except TimeoutError:
                    continue
                with connection, report.open("a") as trace:
                    trace.write(f"Connection from {peer[0]}\n")

        thread = threading.Thread(target=monitor)
        thread.start()
        try:
            yield (None, listener.getsockname()[1], 0, "drop-fixture-password", report)
        finally:
            stop.set()
            thread.join()


def exercise(binary, profile):
    mode = os.environ.get("NETCATTY_LOCALHOST_CASE", "terminals")
    os.environ["SHELL"] = "/bin/bash"
    with socket.socket() as reserved, ssh_fixture(profile, mode, log_sftp=True) as (container, port, other_port, password, probe):
        docker = SSH["docker"]
        vault = profile / "vault.json"
        restore = profile / "session-restore.json"
        cwd = profile / "configured directory"
        cwd.mkdir()
        startup = profile / "started"
        host = {"id": "loopback", "label": NAME, "protocol": "ssh", "hostname": "localhost",
                "port": port, "username": "nctclone", "authMethod": "password", "password": password,
                "os": "linux", "tags": [], "startupCommand": "echo localhost >> " + shlex.quote(str(startup))}
        if mode == "explicit":
            host.update(telnetEnabled=True, connectProtocolBehavior="ask")
        if mode == "device":
            host.update(deviceType="network", distro="ubuntu")
        if mode == "reconnect-inherit":
            host.pop("port")
        if mode == "reconnect-panel":
            reserved.bind(("127.0.0.1", 0))
            host.update(hostname="127.0.0.1", port=reserved.getsockname()[1])
        hosts = [host, dict(host, id="numeric", label="Numeric SSH", hostname="127.0.0.1", startupCommand=""),
                 dict(host, id="upper", label="Uppercase SSH", hostname="LOCALHOST", startupCommand="")]
        if mode == "drop":
            hosts.append(dict(host, id="drop-local", label=DROP_LOCAL, protocol="local",
                              localShell="/bin/bash", localStartDir=str(cwd), startupCommand=""))
        def save_vault():
            vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": hosts, "keys": [], "snippets": []}}))

        save_vault()
        (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc",
            "terminalSettings": {"verifyHostKeys": False, "localShell": "/bin/sh", "localStartDir": str(cwd),
                                 "startupCommandDelayMs": 0}}}))
        if container:
            docker("exec", container, "touch", "/home/nctclone/loopback-proof.txt")

        def server_log():
            if probe:
                return probe.read_text()
            return docker("exec", container, "cat", "/tmp/remote-copy-sshd.log")

        def counts():
            log = server_log()
            return tuple(log.count(term) for term in ("Connection from ", "Accepted password for nctclone"))

        def card_menu(ui, item, name=NAME):
            rect = ui.control("button", name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(rect.x + rect.width // 2, rect.y + rect.height // 2, item)
            ui.click_control("menu item", item)

        def quick(ui, value):
            ui.key("ctrl+j")
            search = ui.control("entry", SEARCH)
            ui.type_text(value)
            ui.wait("Quick Switch filters the entered query", lambda: ui.atspi.Text.get_text(search, 0, -1) == value)
            time.sleep(.2)
            ui.key("Return")

        def pick_workspace_host(ui):
            dialog = ui.control("dialog", "Add to workspace")
            def choice():
                children = [dialog]
                while children:
                    current = children.pop()
                    if current.get_name() == NAME:
                        return current
                    children.extend(n for n in ui.children(current) if n)
            row = ui.wait("host choice inside workspace picker", choice)
            rect = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
            ui.click_control("button", "Add 1")

        def active_pane():
            state = json.loads(restore.read_text())
            workspace = state["workspaces"][state["activeTabId"]]
            return workspace["panes"][workspace["focusedSessionId"]]

        def terminal(ui, label, previous_ptys, expected_port=port, expected_cwd=cwd, expected_counts=(0, 0)):
            ui.control("toggle button", "Compose Bar")
            new_ptys = ui.wait(label + " started a local PTY", lambda: ui.pty_masters() - previous_ptys)
            report = profile / label
            ui.click(740, 390)
            ui.key("ctrl+u")
            ui.type_text('{ echo "$$"; tty; pwd -P; readlink /proc/$$/exe; echo "$SSH_CONNECTION"; } > '
                         + shlex.quote(str(report)))
            ui.key("Return")
            ui.wait(label + " shell wrote proof", lambda: report.is_file() and len(report.read_text().splitlines()) == 5)
            pid, tty, directory, exe, ssh = report.read_text().splitlines()
            assert Path(f"/proc/{pid}/status").is_file() and tty.startswith("/dev/pts/")
            assert int(Path(tty).name) in new_ptys and Path(directory) == expected_cwd and exe.endswith("/bash") and ssh == ""
            if expected_port is not None:
                pane = ui.wait(label + " kept the saved SSH profile", lambda: active_pane() if
                               active_pane().get("hostId") == host["id"] else None)
                assert pane["protocol"] == "ssh" and pane["selectedPort"] == expected_port
                assert pane["networkTarget"] == {"hostname": "localhost", "username": "nctclone", "port": expected_port}
                assert "localShell" not in pane and "launchTarget" not in pane
            assert counts() == expected_counts
            print(label, "local PID", pid, tty, "with system Bash, cwd", directory, "and SSH counts", expected_counts, flush=True)
            return pid

        def edit_host(ui, hostname, new_port=None, via_vault=False):
            if via_vault:
                ui.click(18, 22)
                ui.control("frame", VAULT)
                card_menu(ui, "Edit")
            else:
                ui.open_menu(150, 22, "Edit host")
                ui.click_control("menu item", "Edit host")
            ui.control("button", "Test Connection")
            fields = [("IP or Hostname", hostname)]
            if new_port is not None:
                fields.append(("22", str(new_port)))
            for label, value in fields:
                entry = ui.control("entry", label)
                ui.click_control("entry", label)
                ui.key("ctrl+a")
                ui.type_text(value)
                ui.wait("updated host field " + label, lambda: ui.atspi.Text.get_text(entry, 0, -1) == value)
            test = ui.control("button", "Test Connection").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(test.x + test.width + 18, test.y + test.height // 2)
            ui.wait("host change saved through the editor", lambda: any(item["id"] == host["id"]
                and item["hostname"] == hostname and (new_port is None or item["port"] == new_port)
                for item in json.loads(vault.read_text())["payload"]["hosts"]))
            if via_vault:
                ui.click_control("page tab", NAME)

        with native_window(binary) as ui:
            ui.control("frame", VAULT)
            before = ui.pty_masters()
            if mode == "drop":
                drop = drop_fixture(profile)
                drop_paths = runpy.run_path(str(Path(__file__).with_name("terminal-drop-x11.py")))["drop_paths"]

                quick(ui, NAME)
                terminal(ui, "drop-loopback", before)
                ui.type_text(drop["setup"])
                ui.key("Return")
                ui.wait("Bash installed the real rz wrapper", Path(drop["ready"]).exists)
                with drop_paths(ui, [drop["source"]], 450, 410):
                    try:
                        ui.wait("loose file received by rz on the inferred local PTY", lambda: Path(drop["output"]).is_file()
                                and Path(drop["output"]).read_text() == DROP_CONTENTS)
                    except AssertionError:
                        print(Path(drop["commands"]).read_text(), flush=True)
                        print([(n.get_role_name(), n.get_name()) for n in ui.elements() if
                               n.get_role_name() in ("alert", "notification", "status bar")], flush=True)
                        raise
                assert Path(drop["receipt"]).read_text().startswith("/dev/pts/")
                assert counts() == (0, 0)
                before = ui.pty_masters()
                quick(ui, DROP_LOCAL)
                ui.wait("explicit Local started its own Bash PTY", lambda: ui.pty_masters() - before)
                ui.wait("explicit Local is the active pane", lambda: active_pane().get("hostId") == "drop-local")
                ui.control("toggle button", "Compose Bar")
                ui.click(740, 390)
                ui.type_text("nctdrop(){ printf '%s\\n' \"$@\" > " + shlex.quote(drop["local"])
                             + "; }; touch " + shlex.quote(drop["localReady"]))
                ui.key("Return")
                ui.wait("explicit Local installed the path recorder", Path(drop["localReady"]).exists)
                ui.type_text("nctdrop ")
                with drop_paths(ui, [drop["source"]], 450, 410):
                    time.sleep(.5)
                    ui.key("Return")
                    ui.wait("explicit Local sent one path to Bash", lambda: Path(drop["local"]).is_file()
                            and Path(drop["local"]).read_text() == drop["source"] + "\n")
                ui.type_text(drop["rawCommand"])
                ui.key("Return")
                ui.wait("foreground reader took control of the PTY", Path(drop["rawReady"]).exists)
                with drop_paths(ui, [drop["source"], drop["source"]], 450, 410):
                    ui.wait("foreground reader captured the drop", Path(drop["rawReceipt"]).exists)
                    assert Path(drop["rawReceipt"]).read_bytes() == f'"{drop["source"]}"'.encode()
                assert counts() == (0, 0)
                print("GTK sent bytes over ZMODEM for SSH localhost and one path to explicit Local's Bash and foreground reader", flush=True)
                return
            if mode == "endpoints":
                card_menu(ui, "Edit")
                ui.click_control("button", "Test Connection")
                try:
                    ui.wait("OpenSSH connected for Test Connection", lambda: counts()[0] >= 1)
                except AssertionError:
                    print(server_log(), [(n.get_role_name(), n.get_name()) for n in ui.elements()
                          if n.get_role_name() in ("alert", "status bar", "dialog")], flush=True)
                    raise
                ui.click_control("button", "Continue")
                try:
                    ui.wait("OpenSSH authenticated for Test Connection", lambda: counts()[1] == 1)
                except AssertionError:
                    print(server_log(), [(n.get_role_name(), n.get_name()) for n in ui.elements()
                          if n.get_role_name() in ("alert", "status bar", "dialog")], flush=True)
                    raise
                print("Test Connection authenticated localhost over real SSH", flush=True)
                return
            if mode == "sftp":
                card_menu(ui, "Open SFTP")
                ui.wait("OpenSSH connected for standalone SFTP", lambda: counts()[0] == 1)
                if counts()[1] == 0:
                    ui.wait("SFTP authenticated or requested the test host key",
                            lambda: counts()[1] == 1 or ui.find("button", "Continue"))
                    if counts()[1] == 0:
                        ui.click_control("button", "Continue")
                ui.control("list item", "loopback-proof.txt")
                assert counts() == (1, 1) and not ui.pty_masters()
                print("Vault Open SFTP listed a real remote file over localhost SSH", flush=True)
                return
            if mode == "numeric":
                for label in ("Numeric SSH", "Uppercase SSH"):
                    baseline = counts()
                    quick(ui, label)
                    ui.wait(label + " reached OpenSSH", lambda: counts() == tuple(n + 1 for n in baseline))
                    assert ui.pty_masters() == before
                    print(label, "started the real remote authentication", flush=True)
                return
            if mode == "quick":
                quick(ui, f"ssh -p {other_port} nctclone@localhost")
                port_entry = ui.wait("Quick Connect preserved the SSH port", lambda: next((n for n in ui.elements()
                    if n.get_role_name() == "entry" and n.get_text_iface()
                    and ui.atspi.Text.get_text(n, 0, -1) == str(other_port)), None))
                bounds = port_entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(bounds.x + 4, bounds.y + bounds.height // 2)
                ui.key("Return")
                ui.click_control("button", "Continue")
                ui.control(None, "Password (optional)")
                ui.type_text(password)
                ui.click_control("button", "Continue")
                terminal(ui, "quick-command", before, expected_port=None)
                return
            if mode == "workspace":
                ui.key("ctrl+j")
                ui.click_control("button", "New Workspace")
                pick_workspace_host(ui)
                terminal(ui, "workspace-created", before)
                ui.click_control("button", "Add Terminal")
                pick_workspace_host(ui)
                ui.wait("workspace preserved two saved SSH logical panes", lambda: any(
                    len(ws["panes"]) == 2 and all(pane["protocol"] == "ssh" for pane in ws["panes"].values())
                    for ws in json.loads(restore.read_text())["workspaces"].values()))
                ui.wait("append opened a second local PTY", lambda: len(ui.pty_masters() - before) == 2)
                assert counts() == (0, 0)
                print("workspace append opened a second independent local PTY", flush=True)
                return
            if mode == "explicit":
                card_menu(ui, "Connect")
                port_entry = ui.wait("saved SSH port in protocol dialog", lambda: next((n for n in ui.elements()
                    if n.get_role_name() == "entry" and n.get_text_iface()
                    and ui.atspi.Text.get_text(n, 0, -1) == str(port)), None))
                bounds = port_entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(bounds.x + 4, bounds.y + bounds.height // 2)
                ui.key("ctrl+a")
                ui.type_text(str(other_port))
                ui.key("Return")
                terminal(ui, "explicit-ssh", before, expected_port=other_port)
                return
            if mode == "reconnect-panel":
                card_menu(ui, "Connect")
                retry = ui.control("button", "Start over").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                first = active_pane()
                edit_host(ui, "localhost", via_vault=True)
                ui.wait("previous failed pane is active", lambda: active_pane()["tabId"] == first["tabId"])
                try:
                    ui.click_control("button", "Start over")
                except AssertionError:
                    print([(node.get_role_name(), node.get_name()) for node in ui.elements() if
                           node.get_role_name() in ("frame", "page tab", "button", "alert", "status bar")], flush=True)
                    raise
                terminal(ui, "panel-retry", before, expected_port=None)
                pane = active_pane()
                assert pane["tabId"] == first["tabId"] and pane["selectedPort"] == host["port"]
                print("native connection panel Start over", retry.width, "x", retry.height,
                      "retried the failed connection in the same pane", flush=True)
                return
            if mode in ("reconnect", "reconnect-inherit"):
                inherit = mode == "reconnect-inherit"
                original_port = None if inherit else port
                card_menu(ui, "Connect")
                first_pid = terminal(ui, "before-reconnect", before, original_port)
                first = active_pane()
                if inherit:
                    assert first["protocol"] == "ssh" and first["networkTarget"]["port"] is None
                edit_host(ui, "127.0.0.1", other_port)
                ui.open_menu(150, 22, "Reconnect")
                ui.click_control("menu item", "Reconnect")
                ui.wait("manual Reconnect established a fresh SSH login", lambda: counts() == (1, 1))
                ui.wait("manual Reconnect stopped the old local shell", lambda: not Path(f"/proc/{first_pid}/status").exists())
                ssh_lines = [line for line in server_log().splitlines() if "Connection from " in line]
                assert len(ssh_lines) == 1, ssh_lines
                assert (" port 2222" in ssh_lines[0]) == inherit, ssh_lines
                ui.wait("manual Reconnect kept the same persisted pane", lambda: active_pane()["tabId"] == first["tabId"])
                ui.click(740, 390)
                ui.type_text('echo "$SSH_CONNECTION" > /tmp/after-manual-reconnect')
                ui.key("Return")
                ui.wait("the same visible terminal accepted input on the remote PTY", lambda: docker(
                    "exec", container, "sh", "-c", "test ! -f /tmp/after-manual-reconnect || cat /tmp/after-manual-reconnect"))
                print("Reconnect changed transport in place", "using current Vault port" if inherit else "at the session port", flush=True)
                edit_host(ui, "localhost")
                ui.click_control("button", "Disconnect")
                ui.click(740, 560)
                ui.key("Return")
                second_pid = terminal(ui, "after-retry", before, original_port, expected_counts=(1, 1))
                assert first_pid != second_pid and active_pane()["tabId"] == first["tabId"]
                print("Disconnect and Enter returned the same pane to the local PTY", flush=True)
                return
            card_menu(ui, "Connect")
            terminal(ui, "vault-connect", before)
            tab = next((n for n in ui.elements() if n.get_role_name() == "page tab" and n.get_name() == NAME), None)
            if tab:
                rect = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                print("native SSH tab", rect.width, "x", rect.height, flush=True)
            ui.wait("saved startup command ran on localhost", lambda: startup.is_file() and startup.read_text() == "localhost\n")
            child_cwd = cwd / "child"
            child_cwd.mkdir()
            osc_path = child_cwd.as_uri().replace("file:///", "file://localhost/", 1)
            ui.type_text(f"cd {shlex.quote(str(child_cwd))} && printf '\\033]7;%s\\007' {shlex.quote(osc_path)}")
            ui.key("Return")
            ui.wait("source PTY reported the changed cwd", lambda: active_pane().get("lastCwd") == str(child_cwd))
            before = ui.pty_masters()
            ui.open_menu(150, 22, "Copy Tab")
            ui.click_control("menu item", "Copy Tab")
            terminal(ui, "copy-tab", before, expected_cwd=cwd if mode == "device" else child_cwd)
            if mode == "device":
                assert next(h for h in json.loads(vault.read_text())["payload"]["hosts"]
                            if h["id"] == host["id"])["deviceType"] == "network"
                print("Inferred localhost kept its device override and Copy Tab skipped the reported directory", flush=True)
                return

        with native_window(binary) as ui:
            ui.wait("session restore launched both hidden and focused local PTYs", lambda: len(ui.pty_masters()) == 2)
            assert counts() == (0, 0)
            print("restored both inferred sessions without reaching OpenSSH", flush=True)

        # Changing the Vault address must affect both recovered SSH sessions without losing their saved port.
        host.update(hostname="127.0.0.1", port=other_port, startupCommand="")
        save_vault()
        with native_window(binary) as ui:
            ui.wait("restored SSH sessions used the current non-local address", lambda: counts() == (2, 2))
            assert not ui.pty_masters()
            for line in server_log().splitlines():
                if "Connection from " in line:
                    assert " port 22" in line and " port 2222" not in line, line
            print("edited Vault address recovered over real SSH at the original port for both sessions", flush=True)

        hosts.remove(host)
        save_vault()
        startup.unlink()
        with native_window(binary) as ui:
            ui.wait("removed Vault host recovered with its original localhost fallback", lambda: len(ui.pty_masters()) == 2)
            assert counts() == (2, 2) and not startup.exists()
            print("removed Vault host used the recorded localhost fallback without replaying startup", flush=True)


def reference(checkout, renderer):
    mode = os.environ.get("NETCATTY_LOCALHOST_CASE")
    with tempfile.TemporaryDirectory() as tmp, socket.socket() as reserved, ssh_fixture(Path(tmp), mode) as (container, port, second_port, password, probe):
        reserved.bind(("127.0.0.1", 0))
        fixture = {"container": container, "port": port, "secondPort": second_port,
                   "closedPort": reserved.getsockname()[1], "password": password}
        if mode == "drop":
            fixture["drop"] = drop_fixture(Path(tmp))
            fixture["probe"] = str(probe)
        runner = Path(__file__).with_name("session-window-reference.cjs")
        subprocess.run(["xvfb-run", "-a", "-s", "-screen 0 1440x1000x24", "dbus-run-session", "--", "node", runner, checkout, renderer,
                        "--localhost-terminal"], env={**os.environ, "SHELL": "/bin/bash",
                        "NETCATTY_LOCALHOST_REFERENCE": json.dumps(fixture)}, check=True)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--reference":
        reference(*sys.argv[2:])
    else:
        run_private(exercise, __doc__)
