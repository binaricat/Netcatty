"""Compare OS and accessibility titles after changing pages in an idle native window."""
import base64
import hashlib
import json
import os
import shlex

from native_x11 import native_window, run_private


def window_title(ui, name, window=None, frames=1):
    handle = window or ui.window
    ui.wait("X11 window title " + name, lambda: ui.xdo("getwindowname", handle) == name)

    def frame_named():
        count = 0
        for node in ui.elements():
            if node.get_role_name() == "frame":
                node.clear_cache()
                if node.get_name() == name:
                    count += 1
        return count >= frames

    ui.wait("AT-SPI frame titled " + name, frame_named)
    print("OS window", handle, "and AT-SPI frame:", name, flush=True)


def exercise(binary, profile):
    host = {"id": "title-local", "label": "Window title host", "protocol": "local",
            "hostname": "localhost", "username": "", "localShell": "/bin/sh", "tags": []}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
    salt = os.urandom(32)
    password = "fixture unlock"
    digest = hashlib.sha256(hashlib.pbkdf2_hmac("sha256", password.encode(), salt, 1000)).digest()
    (profile / "settings.json").write_text(json.dumps({
        "settings": {"appLockEnabled": True}, "appLockVerifier": {
            "saltB64": base64.b64encode(salt).decode(), "iterations": 1000,
            "verificationHashB64": base64.b64encode(digest).decode()}}))
    vault_search = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."
    with native_window(binary) as ui:
        def unlock():
            ui.click_control(None, "Enter password to unlock")
            ui.type_text(password)
            ui.key("Return")

        ui.control(None, "Enter password to unlock")
        window_title(ui, "Netcatty")
        unlock()
        ui.control("entry", vault_search)
        window_title(ui, "Vaults")
        for i in range(2):
            ui.click(130, 22)
            ui.wait("Vault search removed", lambda: not ui.find("entry", vault_search))
            window_title(ui, "SFTP")
            ui.click(25, 22)
            ui.control("entry", vault_search)
            window_title(ui, "Vaults")
        ui.key("ctrl+j")
        search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
        ui.type_text(host["label"])
        ui.wait("saved host search", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
        ui.key("Return")
        ui.wait("local terminal has a PTY", lambda: len(ui.pty_masters()) == 1)
        window_title(ui, host["label"])
        def lock():
            title = ui.xdo("getwindowname", ui.window)

            def toolbar_lock():
                for node in ui.elements():
                    if node.get_role_name() != "button" or node.get_name() != "Lock Netcatty":
                        continue
                    frame = node.get_parent()
                    while frame and frame.get_role_name() != "frame":
                        frame = frame.get_parent()
                    if frame and frame.get_name() == title:
                        return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            rect = ui.wait("Lock button in " + title, toolbar_lock)
            ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)

        lock()
        ui.control(None, "Enter password to unlock")
        window_title(ui, "Netcatty")
        unlock()
        ui.control("toggle button", "Compose Bar")
        window_title(ui, host["label"])
        print("Startup and manual lock restore the current page title after unlocking.", flush=True)
        source = ui.window
        ui.open_menu(153, 22, "Copy Tab to New Window")
        ui.click_control("menu item", "Copy Tab to New Window")

        def copied_window():
            handles = ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").split()
            return next((handle for handle in handles if handle != source), None)

        peer = ui.wait("copied session window", copied_window)
        ui.window = peer
        ui.xdo("windowraise", peer, "windowfocus", "--sync", peer)
        ui.wait("two local PTYs", lambda: len(ui.pty_masters()) == 2)
        result = profile / "copied-tty"
        ui.click(320, 300)
        ui.type_text("tty > " + shlex.quote(str(result)))
        ui.key("Return")
        ui.wait("copied window accepted input", lambda: result.exists() and result.read_text().startswith("/dev/pts/"))
        window_title(ui, host["label"], peer)
        ui.window = source
        ui.xdo("windowraise", source, "windowfocus", "--sync", source)
        ui.click(16, 22)
        ui.control("entry", vault_search)
        window_title(ui, "Vaults", source)
        window_title(ui, host["label"], peer)
        ui.window = peer
        ui.xdo("windowraise", peer, "windowfocus", "--sync", peer)
        ui.click(320, 300)
        ui.key("ctrl+comma")
        def settings_window():
            handles = ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").split()
            return next((id for id in handles if id not in (source, peer)), None)

        settings = ui.wait("Settings window", settings_window)
        window_title(ui, "netcatty Settings", settings)
        ui.window = source
        ui.xdo("windowraise", source, "windowfocus", "--sync", source)
        lock()
        for handle in (source, peer, settings):
            window_title(ui, "Netcatty", handle, frames=3)
        ui.type_text(password)
        ui.key("Return")
        window_title(ui, "Vaults", source)
        window_title(ui, host["label"], peer)
        window_title(ui, "netcatty Settings", settings)


if __name__ == "__main__":
    run_private(exercise, __doc__)
