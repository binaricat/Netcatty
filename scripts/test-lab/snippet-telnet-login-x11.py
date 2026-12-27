"""Check Telnet login after actual X11 Snippet, Compose and physical terminal input."""
import json
import os
import socketserver
import threading
import time

from native_x11 import native_window, run_private


class TelnetClient(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(.1)
        incoming = bytearray()
        self.server.clients.append((self.request, incoming, self.client_address[1]))
        while not self.server.done.is_set():
            try:
                chunk = self.request.recv(8192)
            except TimeoutError:
                continue
            except ConnectionError:
                break
            if not chunk:
                break
            incoming.extend(chunk)


class TelnetService(socketserver.ThreadingTCPServer):
    daemon_threads = True


def application_data(received):
    """Remove IAC negotiation while keeping the exact application's CR/LF bytes."""
    raw = bytes(received)
    data = bytearray()
    i = 0
    while i < len(raw):
        if raw[i] != 255:
            data.append(raw[i])
            i += 1
            continue
        if i + 1 == len(raw):
            break
        command = raw[i + 1]
        i += 2
        if command == 255:
            data.append(255)
        elif command in (251, 252, 253, 254):
            i += 1
        elif command == 250:
            end = raw.find(b"\xff\xf0", i)
            if end < 0:
                break
            i = end + 2
    return bytes(data)


def exercise_input(ui, service, mode, history_opener="Open SFTP"):
    if mode in ("paste", "lineDelay"):
        ui.click(350, 300)
        ui.key("ctrl+shift+d")
        ui.wait("split's second Telnet socket", lambda: len(service.clients) == 2)
        ui.click(245, 300)
        ui.open_menu(245, 300, "Broadcast Input")
        ui.click_control("menu item", "Broadcast Input")
        ui.click(245, 300)
        ui.key("ctrl+shift+F9")
        return b"first\r\nsecond\r\n"
    if mode == "compose":
        ui.click_control("toggle button", "Compose Bar")
        field = ui.wait("Compose editor", lambda: next((node for node in ui.elements()
            if node.get_role_name() in ("text", "entry")
            and node.get_state_set().contains(ui.atspi.StateType.EDITABLE)), None))
        rect = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
        ui.type_text("compose-proof")
        ui.key("Return")
        return b"compose-proof\r\n"
    if mode.startswith("history-"):
        if history_opener is None:
            ui.open_menu(350, 300, "Run Script / Snippet")
            ui.click_control("menu item", "Run Script / Snippet")
        else:
            ui.click_control("button", history_opener)
        ui.click_control("button", "History")
        search = ui.control("entry", "Search history...")
        rect = search.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click_control("page tab", "Global")
        run = mode.startswith("history-run")
        name = "Run in terminal" if run else "Paste to terminal"

        def action_buttons():
            return sorted((bounds.y, bounds.x, bounds.width, bounds.height)
                for node in ui.elements()
                if node.get_role_name() == "button" and node.get_name() == name
                if (bounds := node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)).width > 0)

        (y, x, width, height), *_ = ui.wait("Global History row actions", action_buttons)
        if mode.endswith("-detail"):
            ui.click(rect.x + 29, y + height // 2)
            y, x, width, height = ui.wait("expanded History actions",
                                          lambda: action_buttons()[-1] if len(action_buttons()) >= 2 else None)
        x += width // 2
        y += height // 2
        ui.xdo("mousemove", "--window", ui.window, x, y)
        time.sleep(.15)
        ui.click(x, y)
        print(f"{mode} History action strip {width}×{height} px buttons", flush=True)
        return b"history-proof\r\n" if run else b"history-proof"
    if mode == "manual":
        ui.click(350, 300)
        ui.type_text("manual")
        return b"manual"
    return b""


def case(binary, profile, mode):
    with TelnetService(("127.0.0.1", 0), TelnetClient) as service:
        service.clients = []
        service.done = threading.Event()
        service_thread = threading.Thread(target=service.serve_forever, daemon=True)
        service_thread.start()
        host = {"id": "loginbox", "label": "Telnet", "protocol": "telnet",
                "hostname": "127.0.0.1", "telnetPort": service.server_address[1],
                "username": "saved-user", "password": "fixture-secret", "tags": []}
        snippet = {"id": "send", "label": "Send two lines", "command": "first\nsecond",
                   "multiLineRunMode": mode if mode == "lineDelay" else "paste",
                   "shortkey": "Ctrl + Shift + F9"}
        try:
            (profile / "vault.json").write_text(json.dumps({
                "schemaVersion": 1, "payload": {"hosts": [host], "snippets": [snippet], "keys": []},
                "shellHistory": [{"id": "row", "hostId": "local-shell", "hostLabel": "Bash",
                                  "sessionId": "local-shell", "timestamp": 1800000000000,
                                  "command": "history-proof"}]}))
            (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc"}}))
            with native_window(binary) as ui:
                ui.control("frame", "Vaults")
                ui.key("ctrl+j")
                search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(host["label"])
                ui.wait("matching saved host", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
                time.sleep(.2)
                ui.key("Return")
                ui.wait("Telnet socket", lambda: len(service.clients) == 1)
                ui.control("toggle button", "Compose Bar")
                before = exercise_input(ui, service, mode)
                ui.wait("command bytes at every Telnet peer",
                        lambda: all(before in application_data(raw) for _, raw, _ in service.clients))
                for socket, _, _ in service.clients:
                    socket.sendall(b"\r\nUsername: ")
                user = b"saved-user\r\n"
                password = b"fixture-secret\r\n"
                replied = set()
                deadline = time.monotonic() + 2.5
                while time.monotonic() < deadline:
                    for socket, raw, port in service.clients:
                        if port not in replied and user in application_data(raw):
                            socket.sendall(b"\r\nPassword: ")
                            replied.add(port)
                    if all(password in application_data(raw) for _, raw, _ in service.clients):
                        break
                    time.sleep(.03)
                matched = []
                for _, raw, port in service.clients:
                    payload = application_data(raw)
                    print(f"{mode} TCP {port} application bytes {payload!r}", flush=True)
                    expected = before if mode == "manual" else before + user + password
                    matched.append(payload == expected)
                return all(matched)
        finally:
            service.done.set()
            service.shutdown()
            service_thread.join()


def exercise(binary, root):
    results = {}
    modes = ("control", "paste", "lineDelay", "compose", "history-paste", "history-run",
             "history-paste-detail", "history-run-detail", "manual")
    selected = os.environ.get("NETCATTY_TELNET_SNIPPET_CASE")
    assert selected is None or selected in modes, selected
    for mode in (modes if selected is None else (selected,)):
        profile = root / mode
        profile.mkdir()
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(profile)
        results[mode] = case(binary, profile, mode)
    assert all(results.values()), results


if __name__ == "__main__":
    run_private(exercise, __doc__)
