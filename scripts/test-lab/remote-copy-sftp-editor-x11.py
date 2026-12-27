"""Read and save a remote file through the terminal sidebar, Vault SFTP pane and built-in editor."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import time

from native_x11 import native_window, run_private


# Use the same disposable OpenSSH server and login as the remote terminal copy suite.
ssh_fixture = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
openssh = ssh_fixture["openssh"]
docker = ssh_fixture["docker"]
FILENAME = "netcatty-copy-proof.txt"
VAULT_SEARCH = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."


def clipboard():
    result = subprocess.run(["xclip", "-selection", "clipboard", "-out"], capture_output=True, text=True)
    return result.stdout if result.returncode == 0 else None


def editor_has_text(ui, expected, focused=False):
    return any(
        node.get_role_name() == "entry"
        and (not focused or node.get_state_set().contains(ui.atspi.StateType.FOCUSED))
        and node.get_text_iface()
        and ui.atspi.Text.get_text(node, 0, -1) == expected
        for node in ui.elements()
    )


def copy_editor_contents(ui, expected):
    ui.key("ctrl+a")
    ui.key("ctrl+c")
    ui.wait("clipboard matches editor selection", lambda: clipboard() == expected)


def assert_editor_contents(ui, expected):
    ui.control("button", "Find")
    ui.wait("editor loaded the complete remote file", lambda: editor_has_text(ui, expected))
    ui.click(572, 255)
    ui.wait("editor has keyboard focus", lambda: editor_has_text(ui, expected, focused=True))
    copy_editor_contents(ui, expected)


def retry_failed_save(ui, container, path, initial, replacement, failure):
    assert_editor_contents(ui, initial)
    ui.wait("previous save notification cleared", lambda: ui.find("status bar", "Saved successfully") is None)
    ui.type_text(replacement)
    ui.wait("exact replacement in editor", lambda: editor_has_text(ui, replacement, focused=True))
    copy_editor_contents(ui, replacement)
    if failure == "channel":
        workers = docker("exec", container, "ps", "-eo", "pid=,comm=").splitlines()
        newest = max(int(row.split()[0]) for row in workers if row.split()[-1] == "sftp-server")
        docker("exec", container, "kill", "-TERM", str(newest))
        message = "channel"
    elif failure == "permission":
        docker("exec", container, "chmod", "0444", path)
        message = "permission"
    else:
        raise ValueError(f"Unknown NETCATTY_SFTP_SAVE_RETRY failure {failure}")
    ui.key("ctrl+s")
    ui.wait("explicit remote save error", lambda: any(
        node.get_role_name() in ("alert","status bar") and message in (node.get_name() or "").lower()
        for node in ui.elements()))
    digest = lambda value: hashlib.sha256(value.encode()).hexdigest()
    assert docker("exec", container, "sha256sum", path).split()[0] == digest(initial)
    copy_editor_contents(ui, replacement)
    if failure == "permission":
        docker("exec", container, "chmod", "0644", path)
    ui.key("ctrl+s")
    ui.control("status bar", "Saved successfully")
    assert docker("exec", container, "sha256sum", path).split()[0] == digest(replacement)
    print("Save retry preserved the failed draft and wrote exact bytes:", failure, flush=True)
    ui.click(25,425)
    ui.wait("saved editor closed", lambda: ui.find("button","Find") is None)


def editor_round_trip(ui, container, initial, replacement, drop_subsystem=False):
    ui.wait("previous save notification cleared", lambda: ui.find("status bar", "Saved successfully") is None)
    assert_editor_contents(ui, initial)
    ui.type_text(replacement)
    ui.wait("exact edited document value", lambda: editor_has_text(ui, replacement, focused=True))
    copy_editor_contents(ui, replacement)
    if drop_subsystem:
        processes = docker("exec", container, "ps", "-eo", "pid=,comm=")
        pids = [line.split()[0] for line in processes.splitlines()
                if line.split()[-1] == "sftp-server"]
        assert pids, processes
        docker("exec", container, "kill", "-TERM", *pids)
    ui.key("ctrl+s")
    expected = initial if drop_subsystem else replacement
    digest = hashlib.sha256(expected.encode()).hexdigest()
    if drop_subsystem:
        # Give the actual failed write time to settle before checking the draft and server.
        time.sleep(1.5)
        ui.click(572, 255)
        ui.key("ctrl+a")
        ui.key("ctrl+c")
        assert clipboard() == replacement
    if not drop_subsystem:
        ui.control("status bar", "Saved successfully")
    ui.wait("exact saved bytes on the server", lambda: docker(
        "exec", container, "sha256sum", f"/home/nctclone/{FILENAME}"
    ).split()[0] == digest)
    if drop_subsystem:
        print("Lost SFTP subsystem preserved both the server file and the unsaved draft.", flush=True)
        return
    ui.click(25, 425)
    ui.wait("saved editor closed", lambda: ui.find("button", "Find") is None)


def check_editor_chords(ui, container, path, label):
    original = subprocess.check_output(["docker", "exec", container, "cat", path], text=True)
    expected = hashlib.sha256(original.encode()).hexdigest()
    def editor_point():
        for node in ui.elements():
            if (node.get_role_name() != "entry" or not node.get_text_iface()
                    or ui.atspi.Text.get_text(node, 0, -1) != original):
                continue
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            if rect.width > 0 and rect.height > 0:
                return (rect.x + min(40, rect.width // 2), rect.y + min(12, rect.height // 2))

    x, y = ui.wait("visible document containing exact remote bytes", editor_point)
    print(label, "document hit point", x, y, flush=True)
    ui.click(x, y)
    ui.wait("loaded document has focus", lambda: editor_has_text(ui, original, focused=True))

    def document_value():
        for node in ui.elements():
            if node.get_role_name() == "entry" and node.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                return (ui.atspi.Text.get_text(node, 0, -1),)

    def replace(text):
        ui.click(x, y)
        current, = ui.wait("focused document before selecting all", document_value)
        copy_editor_contents(ui, current)
        ui.type_text(text)
        ui.wait("focused editor has exact draft " + text, lambda: editor_has_text(ui, text, focused=True))

    def digest():
        return docker("exec", container, "sha256sum", path).split()[0]

    for index, chord in enumerate(("ctrl+shift+s", "ctrl+alt+s", "super+s")):
        draft = label + "-dirty-" + str(index)
        replace(draft)
        copy_editor_contents(ui, draft)
        ui.key(chord)
        time.sleep(0.4)
        assert digest() == expected, f"{label} wrote the unsaved draft on {chord}"

    def finding():
        return ui.find("button", "Match Case") is not None

    for chord in ("ctrl+shift+f", "ctrl+alt+f", "super+f"):
        ui.click(x, y)
        ui.key(chord)
        time.sleep(0.2)
        assert not finding(), f"{label} opened the file's Find widget on {chord}"
    ui.click(x, y)
    ui.key("ctrl+f")
    ui.wait("editor Find opened", finding)
    ui.key("Escape")
    ui.wait("editor Find closed", lambda: not finding())

    saved = label + "-saved"
    replace(saved)
    copy_editor_contents(ui, saved)
    assert digest() == expected
    ui.key("ctrl+s")
    ui.wait("single Ctrl+S wrote exact remote bytes", lambda: digest() == hashlib.sha256(saved.encode()).hexdigest())
    print(label, "Ctrl+S saved the copied selection; Ctrl+F opened Find; modified chords preserved the remote file and left Find closed.", flush=True)


def editor_tab_menu(ui, container, remote_file, replacement, shortcut_source=None):
    closing = os.environ.get("NETCATTY_SFTP_EDITOR_CLOSING")
    check_titles = bool(shortcut_source or closing) or os.environ.get("NETCATTY_TEST_WINDOW_TITLES") == "1"

    def assert_title(handle, name):
        ui.wait("OS title " + name, lambda: ui.xdo("getwindowname", handle) == name)
        ui.control("frame", name)
        print("OS window", handle, "and AT-SPI frame:", name, flush=True)

    def bounds(node):
        return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def open_tab_menu():
        r = bounds(ui.control("page tab", FILENAME))
        ui.open_menu(r.x + 20, r.y + r.height // 2, "Close")

    def first_item(name):
        ui.key("Down")
        ui.wait("keyboard focus on " + name, lambda: ui.control("menu item", name)
                .get_state_set().contains(ui.atspi.StateType.FOCUSED))

    if shortcut_source:
        check_editor_chords(ui, container, remote_file, shortcut_source + "-modal")
        ui.control("status bar", "Saved successfully")
        ui.wait("save notification cleared from the modal toolbar", lambda: ui.find("status bar", "Saved successfully") is None)
    ui.click_control("button", "Maximize")
    ui.control("page tab", FILENAME)
    if check_titles:
        assert_title(ui.window, FILENAME)
    if shortcut_source:
        check_editor_chords(ui, container, remote_file, shortcut_source + "-tab")
    else:
        ui.click(550, 255)
        open_tab_menu()
        first_item("Open in editor window")
        ui.key("Escape")
        ui.wait("Escape closed the editor tab menu", lambda: not ui.find("menu", ""))
        ui.click(550, 255)
        ui.key("ctrl+a")
        ui.type_text(replacement)
        if check_titles:
            ui.wait("main editor contains the changed document", lambda: editor_has_text(ui, replacement, focused=True))
            assert_title(ui.window, FILENAME)
        ui.key("ctrl+s")
        ui.wait("remote editor saved chosen text", lambda: docker("exec", container, "cat", remote_file) == replacement)
    open_tab_menu()
    first_item("Open in editor window")
    ui.key("Return")
    def separate_window():
        windows = ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").split()
        return next((win for win in windows if win != ui.window), None)

    popup = ui.wait("separate editor window", separate_window)
    if check_titles:
        main = ui.window
        assert_title(main, "Vaults")
        assert_title(popup, FILENAME)
        ui.window = popup
        ui.xdo("windowraise", popup, "windowfocus", "--sync", popup)
        if shortcut_source:
            check_editor_chords(ui, container, remote_file, shortcut_source + "-window")
        else:
            ui.click(445, 260)
            ui.key("ctrl+a")
            ui.type_text("Detached title")
            assert_title(popup, "* " + FILENAME)
            ui.key("ctrl+s")
            ui.wait("detached editor saved the exact content", lambda: docker("exec", container, "cat", remote_file) == "Detached title")
            assert_title(popup, FILENAME)
        assert_title(main, "Vaults")
        ui.window = main
    if closing:
        from sftp_editor_closing import closing_transfer
        closing_transfer(ui, docker, container, remote_file, main, popup, closing)
        return
    # Each run has its own X server, and activating a detached window requires an X11 WM.
    wm = subprocess.Popen(["xfwm4", "--replace", "--compositor=off"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        ui.wait("private X11 window manager", lambda: "window id #" in subprocess.check_output(
            ["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"], text=True))
        ui.xdo("windowactivate", "--sync", ui.window)
        open_tab_menu()
        first_item("Focus editor window")
        ui.key("Return")
        ui.wait("existing editor window focused", lambda: ui.xdo("getactivewindow") == popup)
    finally:
        wm.terminate()
        wm.wait(timeout=5)
    print("Editor menu, remote save, pop-out and focus existing window passed.", flush=True)


def exercise(binary, profile):
    pending_source = os.environ.get("NETCATTY_SFTP_EDITOR_PENDING")
    with openssh(log_sftp=bool(pending_source)) as (container, port, _, password):
        initial = "ORIGINAL_FILE\n"
        replacement = "SFTP_EDITOR_WRITE"
        home_file = f"/home/nctclone/{FILENAME}"
        docker("exec", "-i", "-u", "nctclone", container, "sh", "-c", 'cat > "$1"',
               "sh", home_file, input=initial)
        docker("exec", container, "ln", home_file, f"/srv/source work/{FILENAME}")
        # More than 50 entries exercise the same row through the virtualized Vault file list.
        docker("exec", "-u", "nctclone", container, "sh", "-eu", "-c",
               'i=0; while [ "$i" -lt 60 ]; do : > "/home/nctclone/zz-file-$i"; i=$((i + 1)); done')


        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(profile)
        host = {"id": "saved-ssh", "label": "Editor source", "protocol": "ssh",
                "hostname": "127.0.0.1", "port": port, "username": "nctclone",
                "authMethod": "password", "password": password, "tags": []}
        (profile / "vault.json").write_text(json.dumps({
            "schemaVersion": 1, "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}
        }))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "fileAssociations": [{"extension": "txt", "opener": "builtin-editor"}],
            "sftpDoubleClickBehavior": "open", "sftpDefaultViewMode": "tree", "terminalSettings": {"verifyHostKeys": False}
        }}))
        with native_window(binary) as ui:
            ui.control("entry", VAULT_SEARCH)
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("host search", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            time.sleep(.18)
            ui.key("Return")
            ui.control("toggle button", "Compose Bar")

            def shell_identity(marker):
                last_input = 0
                def reply():
                    nonlocal last_input
                    result = docker("exec", container, "sh", "-c",
                                    'test ! -f "$1" || cat "$1"', "sh", marker).splitlines()
                    if len(result) == 4:
                        return result
                    if time.monotonic() - last_input >= 1:
                        ui.click(310, 365)
                        ui.key("ctrl+c")
                        command = ("cd '/srv/source work' && "
                                   "printf '\\033]7;file://localhost/srv/source%%20work\\007' && "
                                   f'{{ echo "$SSH_CONNECTION"; tty; pwd -P; id -un; }} > {marker}')
                        subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=command,
                                       text=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                       check=True)
                        ui.key("ctrl+shift+v")
                        ui.key("Return")
                        last_input = time.monotonic()
                return ui.wait(f"source shell identity {marker}", reply)

            source = shell_identity("/tmp/sftp-editor-before")
            assert source[2:] == ["/srv/source work", "nctclone"], source
            compose = ui.control("toggle button", "Compose Bar")
            bounds = compose.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(bounds.x + bounds.width // 2 - 52, bounds.y + bounds.height // 2)

            def sessions():
                log = docker("exec", container, "cat", "/tmp/remote-copy-sshd.log")
                return [line for line in log.splitlines() if "subsystem 'sftp'" in line]

            def open_file_row(action, expected_role):
                row = ui.control(None, FILENAME)
                assert row.get_role_name() == expected_role, row.get_role_name()
                rect = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                x, y = rect.x + rect.width // 2, rect.y + rect.height // 2
                ui.open_menu(x, y, action)
                item = ui.control("menu item", action)
                extents = item.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                assert extents.width > 0 and extents.height == 32, (extents.width, extents.height)
                print(row.get_role_name(), FILENAME, action, "menu item geometry",
                      extents.width, extents.height, flush=True)
                ui.click_control("menu item", action)

            def verify_channels(expected_count):
                channels = sessions()
                assert len(channels) == expected_count, channels
                source_port = source[0].split()[1]
                assert all(f"port {source_port} " in channel for channel in channels), channels
                return channels[-1]

            ui.wait("SFTP sidebar connected", sessions)
            if os.environ.get("NETCATTY_SFTP_MENU_KEYS") == "1":
                ui.click(340, 360)
                ui.type_text("stty raw -echo; cat > /tmp/menu-wire")
                ui.key("Return")
                ui.wait("remote shell started the byte recorder", lambda: docker("exec", container, "sh", "-c",
                        "test -f /tmp/menu-wire && echo ready || true") == "ready")

                def wire():
                    return subprocess.check_output(["docker", "exec", container, "cat", "/tmp/menu-wire"])

                def file_menu(role, select=False):
                    def open_current_row():
                        if ui.find("menu item", "Open"):
                            return True
                        item = ui.find(role, FILENAME)
                        if item:
                            rect = item.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                            if rect.width > 0 and rect.height > 0:
                                ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2, 3)
                        return False

                    ui.wait("file menu on the current row", open_current_row)
                    ui.key("Down")
                    ui.wait("focused file command", lambda: ui.control("menu item", "Open")
                            .get_state_set().contains(ui.atspi.StateType.FOCUSED))
                    if select:
                        ui.key("Return")
                        return
                    ui.key("z")
                    ui.key("Escape")
                    ui.wait("Escape closed the file menu", lambda: not ui.find("menu", ""))
                    ui.type_text("neutral")

                ui.type_text("before")
                ui.wait("original SSH input reached the server", lambda: wire() == b"before")
                file_menu("tree item")
                ui.click(340, 360)
                ui.type_text("after")
                ui.wait("only focused terminal input reached the server", lambda: wire() == b"beforeafter")
                file_menu("tree item", select=True)
                editor_round_trip(ui, container, initial, replacement)
                def open_vault():
                    if ui.find("frame", "Vaults"):
                        return True
                    ui.click(16, 22)
                    return False

                ui.wait("Vaults tab selected", open_vault)
                ui.open_menu(440, 220, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")
                ui.wait("Vault SFTP connected", lambda: len(sessions()) == 2)
                file_menu("list item")
                file_menu("list item", select=True)
                editor_round_trip(ui, container, replacement, "DUAL_PANE_WRITE")
                assert wire() == b"beforeafter", wire()
                print("Keyboard opened and saved the exact file from tree and list. The SSH PTY received only beforeafter.", flush=True)
                return
            open_file_row("Open", "tree item")
            if pending_source == "sidebar":
                from sftp_editor_pending import pending_editor
                pending_editor(ui, container, home_file, pending_source, docker, copy_editor_contents)
                return
            shortcut_source = os.environ.get("NETCATTY_SFTP_EDITOR_CHORDS")
            if (shortcut_source == "sidebar" or os.environ.get("NETCATTY_CONTEXT_MENU_KEYS") == "1"
                    or os.environ.get("NETCATTY_SFTP_EDITOR_CLOSING")):
                editor_tab_menu(ui, container, home_file, replacement, shortcut_source)
                return
            retry = os.environ.get("NETCATTY_SFTP_SAVE_RETRY")
            if retry:
                retry_failed_save(ui, container, home_file, initial, replacement, retry)
            else:
                editor_round_trip(ui, container, initial, replacement)
            assert shell_identity("/tmp/sftp-sidebar-after") == source
            print("Sidebar editor round trip:", verify_channels(2 if retry == "channel" else 1), "shell still on", source[1], flush=True)

            def open_vault_sftp():
                ui.click(16, 22)
                ui.control("entry", VAULT_SEARCH)
                ui.open_menu(440, 220, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")

            open_vault_sftp()
            ui.wait("Vault SFTP connected", lambda: len(sessions()) == (3 if retry == "channel" else 2))
            open_file_row("Open", "list item")
            if pending_source == "dual":
                from sftp_editor_pending import pending_editor
                pending_editor(ui, container, home_file, pending_source, docker, copy_editor_contents)
                return
            if shortcut_source == "dual":
                editor_tab_menu(ui, container, home_file, "DUAL_EDITOR_WRITE", shortcut_source)
                return
            if retry:
                retry_failed_save(ui, container, home_file, replacement, "DUAL_PANE_WRITE", retry)
            else:
                editor_round_trip(ui, container, replacement, "DUAL_PANE_WRITE")
            ui.click(180, 22)
            ui.control("toggle button", "Compose Bar")
            assert shell_identity("/tmp/sftp-dual-after") == source
            print("Vault SFTP editor round trip:", verify_channels(4 if retry == "channel" else 2), "shell still on", source[1], flush=True)
            open_vault_sftp()
            open_file_row("Open", "list item")
            if retry:
                assert_editor_contents(ui, "DUAL_PANE_WRITE")
            else:
                editor_round_trip(ui, container, "DUAL_PANE_WRITE", "UNSAVED_DRAFT", drop_subsystem=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
