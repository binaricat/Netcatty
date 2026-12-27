"""Close the last SFTP tab in each pane on the release or GPUI. Use NETCATTY_SFTP_FIRST=host|direct."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys

from native_x11 import native_window, run_private

LAB = Path(__file__).parent
fixture = runpy.run_path(str(LAB / "remote-copy-x11.py"))
docker = fixture["docker"]


def exercise(binary, profile, reference=None):
    direct = os.environ.get("NETCATTY_SFTP_FIRST", "host") == "direct"
    with fixture["openssh"](log_sftp=True) as (container, port, _, password):
        docker("exec", "-u", "nctclone", container, "sh", "-c", "cd && echo ordered > last-proof.txt")
        hold = os.environ.get("NETCATTY_SFTP_LAST_HANDSHAKE") == "1"
        if hold:
            docker("exec", "-i", container, "sh", "-eu", input="""mv /usr/local/bin/log-sftp /usr/local/bin/log-sftp-real
cat > /usr/local/bin/log-sftp <<'SH'
#!/bin/sh
if test -e /tmp/hold-handshake; then
  echo $$ > /tmp/entered-handshake
  while test -e /tmp/hold-handshake; do sleep .1; done
fi
exec /usr/local/bin/log-sftp-real
SH
chmod 755 /usr/local/bin/log-sftp
touch /tmp/hold-handshake
""")
        if reference:
            spec = dict(container=container, port=port, password=password, tray=direct, direct=direct, hold=hold,
                        side=os.environ.get("NETCATTY_SFTP_SIDEBAR_REFERENCE") == "1")
            subprocess.run(["dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1440x1000x24",
                            "node", str(LAB / "session-window-reference.cjs"), *reference],
                           env={**os.environ, "NETCATTY_SFTP_LAST_SPEC": json.dumps(spec)}, check=True)
            return
        host = dict(id="ssh-last", label="Only SFTP", protocol="ssh", hostname="127.0.0.1", port=port,
                    username="nctclone", password=password, authMethod="password", tags=[])
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "sftpDefaultViewMode": "tree", "systemPrefs": {"closeToTray": direct}, "terminalSettings": {"verifyHostKeys": False}}}))

        def workers():
            return docker("exec", container, "sh", "-c", "ps -C sftp-server -o pid= || true").split()

        with native_window(binary) as ui:
            def rect(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def click(node, button=1):
                b = rect(node)
                ui.click(b.x + b.width / 2, b.y + b.height / 2, button)

            def show_vault():
                if ui.xdo("getwindowname", ui.window) == "Vaults":
                    return True
                ui.click(16, 22)

            def host_request():
                ui.wait("host Vault", show_vault)
                b = rect(ui.control("button", host["label"]))
                ui.open_menu(b.x + b.width / 2, b.y + b.height / 2, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")

            def close(label, middle):
                tab = ui.control("page tab", label)
                if middle:
                    click(tab, 2)
                else:
                    b = rect(tab)
                    ui.xdo("mousemove", "--window", ui.window, int(b.x + b.width / 2), int(b.y + b.height / 2))
                    close_button = ui.wait("Close within " + label, lambda: next(
                        (n for n in ui.children(tab) if n and n.get_name() == "Close"), None))
                    click(close_button)

            def empty_actions():
                return [n for n in ui.elements() if n.get_role_name() == "button" and n.get_name() == "Select host"]

            if hold:
                host_request()
                def entered():
                    return docker("exec", container, "sh", "-c", "test ! -e /tmp/entered-handshake || cat /tmp/entered-handshake")
                pid = ui.wait("real SFTP handshake reached the server gate", entered)
                assert pid.isdecimal()
                close(host["label"], False)
                ui.wait("tab gone before handshake returned", lambda: ui.find("page tab", host["label"]) is None)
                docker("exec", container, "rm", "/tmp/hold-handshake")
                ui.wait("closed handshake released its exact process", lambda: docker("exec", container, "sh",
                        "-c", 'test -d "/proc/$1" || echo released', "sh", pid) == "released")
                assert not workers() and ui.find("page tab", host["label"]) is None
                host_request()
                ui.wait("subsequent open reaches the real file", lambda: ui.find(None, "last-proof.txt") and workers())
                print("Closed pending SFTP handshake; original process exited and the same real endpoint reopened.", flush=True)
                return
            if direct:
                home_dir = Path.home()
                known_entry = next((p for p in sorted(home_dir.iterdir()) if not p.name.startswith(".")), None)
                ui.click(50, 20)
                ui.key("ctrl+2")
                ui.control("page tab", "Local")
                if known_entry:
                    ui.control(None, known_entry.name)
                ui.click(620, 81)
                def local_home_path():
                    return any(n.get_role_name() == "entry" and rect(n).x < 640 and n.get_text_iface()
                               and ui.atspi.Text.get_text(n, 0, -1) == str(home_dir) for n in ui.elements())
                ui.wait("direct SFTP entry browses the real local home", local_home_path)
                ui.key("Escape")
            for middle in (False, True):
                host_request()
                ui.control(None, "last-proof.txt")
                ui.wait("one real OpenSSH browse channel", lambda: len(workers()) == 1)
                close(host["label"], middle)
                ui.wait("remote tab removed", lambda: ui.find("page tab", host["label"]) is None)
                ui.wait("last remote channel released", lambda: not workers())
                assert ui.find("page tab", "Local") and len(empty_actions()) == 1

            # Navigate the original local tab before closing it. A replacement must
            # restore the local home and discard this tab's path.
            folder = profile / "start-here"
            folder.mkdir()
            marker = "original-local-tab-only.txt"
            (folder / marker).touch()
            ui.click(620, 81)
            def path_input():
                return next((n for n in ui.elements() if n.get_role_name() == "entry"
                             and 0 <= rect(n).x < 640 and 50 < rect(n).y < 111), None)
            field = ui.wait("local address bar editable", path_input)
            click(field)
            ui.key("ctrl+a")
            ui.type_text(str(folder))
            ui.key("Return")
            ui.control(None, marker)
            close("Local", False)
            if not direct:
                ui.wait("one-time local bootstrap after Vault supplied the first pair",
                        lambda: ui.find("page tab", "Local") and len(empty_actions()) == 1 and ui.find(None, marker) is None)
                close("Local", True)
            ui.wait("both panes empty with independent host actions", lambda: len(empty_actions()) == 2)
            assert ui.find("page tab", "Local") is None and ui.xdo("getwindowname", ui.window) == "SFTP"
            left_action, right_action = sorted(empty_actions(), key=lambda n: rect(n).x)

            def open_host_search(action):
                click(action)
                search = ui.control("entry", "Search SSH hosts...")
                ui.wait("host picker focused its input", lambda: search.get_state_set().contains(ui.atspi.StateType.FOCUSED))
                return search

            def close_search():
                ui.key("Escape")
                ui.wait("host picker closed", lambda: not ui.find("entry", "Search SSH hosts..."))

            def type_query(search, query):
                ui.key("ctrl+a")
                ui.type_text(query)
                ui.wait("picker received the query", lambda: ui.atspi.Text.get_text(search, 0, -1) == query)

            type_query(open_host_search(right_action), "right picker search")
            close_search()
            left_search = open_host_search(left_action)
            assert ui.atspi.Text.get_text(left_search, 0, -1) == ""
            type_query(left_search, "left picker search")
            close_search()
            search = open_host_search(right_action)
            assert ui.atspi.Text.get_text(search, 0, -1) == "right picker search"
            ui.key("ctrl+a")
            ui.type_text(host["label"])
            ui.wait("host picker narrowed", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            ui.key("Down")
            ui.key("Return")
            ui.wait("empty pane reconnected to original real file", lambda: ui.find(None, "last-proof.txt") and workers())
            assert ui.find("page tab", "Local") is None

            add_button = ui.control("button", "Add")
            added_search = open_host_search(add_button)
            assert ui.atspi.Text.get_text(added_search, 0, -1) == ""
            type_query(added_search, "add picker search")
            close_search()
            assert ui.atspi.Text.get_text(open_host_search(add_button), 0, -1) == "add picker search"
            close_search()
            print("First entry", "direct" if direct else "Vault host", "X and middle close real channels; reopened pickers focused independent queries; real SSH reconnected.", flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--reference":
        exercise(None, None, [str(Path(arg).resolve()) for arg in sys.argv[2:]])
    else:
        run_private(exercise, "sftp-last-tab-x11.py PATH_TO_BINARY | --reference ELECTRON_CHECKOUT VITE_DIST")
