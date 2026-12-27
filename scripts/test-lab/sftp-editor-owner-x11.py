"""Close the real source window or one SFTP tab while its independent editor is saving."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import subprocess

from native_x11 import native_window, run_private

lab = Path(__file__).parent
shells = runpy.run_path(str(lab / "local-reconnect-x11.py"))
ssh = runpy.run_path(str(lab / "remote-copy-x11.py"))


def exercise(binary, profile):
    mode = os.environ["NETCATTY_SFTP_EDITOR_OWNER"]
    refuse = os.environ.get("NETCATTY_SFTP_EDITOR_OWNER_PERMISSION") == "1"
    assert mode in ("main", "peer", "sftp", "last-sftp")
    docker = ssh["docker"]
    first, second = "proof.txt", "aaa-second.txt"
    with ssh["openssh"](log_sftp=True) as (container, port, other_port, password):
        local = {"id": "local", "label": "Snapshot host", "hostname": "localhost", "username": "",
                 "protocol": "local", "os": "linux", "localShell": "/bin/bash", "tags": []}
        remote = {"id": "ssh-a", "label": "Owner Alpha", "protocol": "ssh", "hostname": "127.0.0.1",
                  "port": port, "username": "nctclone", "authMethod": "password", "password": password,
                  "tags": []}
        other = dict(remote, id="ssh-b", label="Owner Beta", port=other_port)
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [local, remote, other], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "systemPrefs": {"closeToTray": False},
            "fileAssociations": [{"extension": "txt", "opener": "builtin-editor"}],
            "sftpDoubleClickBehavior": "open", "terminalSettings": {"verifyHostKeys": False}}}))
        path = lambda filename: "/home/nctclone/" + filename
        for name, initial in ((first, "ORIGINAL"), (second, "SECOND")):
            docker("exec", "-i", "-u", "nctclone", container, "sh", "-c",
                   'cat > "$1"', "sh", path(name), input=initial)
        disk = lambda filename: docker("exec", container, "cat", path(filename))

        with native_window(binary) as ui, ExitStack() as cleanup:
            wm = None
            shells["open_saved"](ui)
            shells["tab_action"](ui, "Copy Tab to New Window")
            primary = shells["focus_popup"](ui)
            peer = ui.window
            owner, survivor = (peer, primary) if mode == "peer" else (primary, peer)
            ui.wait("two independent local shell windows", lambda: len(ui.pty_masters()) == 2)

            def activate(window):
                ui.window = window
                if wm is None:
                    ui.xdo("windowraise", window, "windowfocus", "--sync", window)
                else:
                    ui.xdo("windowactivate", "--sync", window)

            def visible():
                found = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                        str(ui.process.pid), "--name", ".*"],
                                       capture_output=True, text=True)
                return set(found.stdout.split()) if found.returncode == 0 else set()

            def rect(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def click(node):
                r = rect(node)
                assert r.width > 0 and r.height > 0
                ui.click(r.x + r.width / 2, r.y + r.height / 2)

            def named(role, label):
                title = ui.xdo("getwindowname", ui.window)
                def own():
                    for n in ui.elements():
                        if n.get_role_name() == role and n.get_name() == label:
                            ancestor = n
                            while ancestor and ancestor.get_role_name() != "frame":
                                ancestor = ancestor.get_parent()
                            if ancestor and ancestor.get_name() == title:
                                return n
                return ui.wait(label + " in its owning window", own)

            def menu(node, action):
                r = rect(node)
                ui.open_menu(r.x + r.width / 2, r.y + r.height / 2, action)
                ui.click_control("menu item", action)

            def edit(before, after):
                node = ui.wait("editor showing " + before, lambda: document(before))
                r = rect(node)
                ui.click(r.x + min(45, r.width / 2), r.y + min(12, r.height / 2))
                ui.key("ctrl+a")
                ui.type_text(after)
                ui.wait("edited document " + after, lambda: document(after))

            def document(value):
                return next((n for n in ui.elements()
                             if n.get_role_name() == "entry" and n.get_text_iface()
                             and ui.atspi.Text.get_text(n, 0, -1) == value and rect(n).width > 0), None)

            def open_connection(label):
                activate(owner)
                def show_vault():
                    if ui.xdo("getwindowname", owner) == "Vaults":
                        return True
                    ui.click(16, 22)
                ui.wait("Vault activated in the requesting source", show_vault)
                search = ui.control("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
                click(search)
                ui.key("ctrl+a")
                ui.type_text(label)
                ui.wait("Vault filtered to the requested host", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
                ui.open_menu(440, 220, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")

            def pop_out(name, before, after):
                row = ui.control("list item", name)
                menu(row, "Open")
                edit(before, after)
                f = rect(named("button", "Find"))
                ui.click(f.x + 295, f.y + f.height / 2)

            open_connection(remote["label"])
            pop_out(first, "ORIGINAL", "FIRST_IN_PROGRESS")
            popup = ui.wait("independent editor window", lambda: next(iter(visible() - {owner, survivor}), None))
            assert popup
            def workers():
                return set(docker("exec", container, "sh", "-c", "ps -C sftp-server -o pid= || true").split())
            first_workers = workers()
            assert first_workers
            open_connection((other if mode == "sftp" else remote)["label"])
            pop_out(second, "SECOND", "SECOND_INDEPENDENT_DRAFT")
            activate(popup)
            click(named("page tab", first))
            # GPUI requests X11 activation through the window manager.
            wm = subprocess.Popen(["xfwm4", "--replace", "--compositor=off"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            cleanup.callback(wm.wait, timeout=5)
            cleanup.callback(wm.terminate)
            ui.wait("private X11 window manager", lambda: "window id #" in subprocess.check_output(
                ["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"], text=True))
            activate(popup)
            edit("FIRST_IN_PROGRESS", "FIRST_TO_SAVE")

            def request():
                activate(owner)
                if mode in ("sftp", "last-sftp"):
                    tab = named("page tab", remote["label"])
                    r = rect(tab)
                    ui.xdo("mousemove", "--window", owner, int(r.x + r.width / 2), int(r.y + r.height / 2))
                    close = ui.wait("Close within the requested SFTP tab",
                                    lambda: next((n for n in ui.children(tab) if n and n.get_name() == "Close"), None))
                    click(close)
                else:
                    ui.request_close()
                ui.control("dialog", first + " has unsaved changes. Save before closing?")
                ui.wait("request focused the editor that owns the prompt",
                        lambda: ui.xdo("getactivewindow") == popup)
                ui.window = popup

            pids = docker("exec", container, "ps", "-C", "sftp-server", "-o", "pid=").split()
            assert pids and all(pid.isdecimal() for pid in pids)
            docker("exec", container, "kill", "-STOP", *pids)
            try:
                ui.key("ctrl+s")
                request()
                ui.click_control("button", "Cancel")
                ui.wait("cancel dismissed only the unsaved prompt",
                        lambda: ui.find("button", "Save and close") is None)
                assert visible() == {primary, peer, popup}
                request()
                ui.click_control("button", "Save and close")
                assert visible() == {primary, peer, popup}
                assert disk(first) == "ORIGINAL" and disk(second) == "SECOND"
                if refuse:
                    docker("exec", container, "chmod", "0444", path(first))
            finally:
                docker("exec", container, "kill", "-CONT", *pids)
            if refuse:
                ui.wait("server permission error delivered to the detached editor", lambda: any(
                    n.get_role_name() in ("alert", "status bar") and "permission" in (n.get_name() or "").lower()
                    for n in ui.elements()))
                assert disk(first) == "ORIGINAL" and disk(second) == "SECOND"
                assert visible() == {primary, peer, popup} and document("FIRST_TO_SAVE")
                docker("exec", container, "chmod", "0644", path(first))
                request()
                ui.click_control("button", "Save and close")
            ui.wait("first saved to its original remote file", lambda: disk(first) == "FIRST_TO_SAVE")
            if mode == "sftp":
                ui.wait("second owner's independent draft is active",
                        lambda: document("SECOND_INDEPENDENT_DRAFT") and ui.find("page tab", first) is None)
                assert ui.find("page tab", other["label"])
                assert ui.find("page tab", remote["label"]) is None
                ui.wait("closed SFTP browse channel released", lambda: not (first_workers & workers()))
                assert disk(second) == "SECOND"
                activate(popup)
                edit("SECOND_INDEPENDENT_DRAFT", "SECOND_EXPLICIT_SAVE")
                ui.key("ctrl+s")
                ui.wait("remaining file editable after other owner closed", lambda: disk(second) == "SECOND_EXPLICIT_SAVE")
                assert visible() == {primary, peer, popup}
            else:
                ui.control("dialog", second + " has unsaved changes. Save before closing?")
                assert visible() == {primary, peer, popup}
                ui.click_control("button", "Save and close")
                if mode == "last-sftp":
                    ui.wait("both owner windows remain", lambda: visible() == {primary, peer})
                    ui.wait("final OpenSSH browse channel released", lambda: not workers())
                    assert ui.find("page tab", remote["label"]) is None
                else:
                    ui.wait("request finished on the original source window", lambda: visible() == {survivor})
                assert disk(second) == "SECOND_INDEPENDENT_DRAFT"
            activate(survivor)
            marker = profile / "survivor-verified"
            shells["shell_input"](ui, "printf independent > " + str(marker))
            ui.wait("unrelated source shell remains usable", lambda: marker.exists() and marker.read_text() == "independent")
            print(mode, "two real files, the requested owner, surviving shell and pending-write cancellation verified.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "sftp-editor-owner-x11.py PATH_TO_BINARY")
