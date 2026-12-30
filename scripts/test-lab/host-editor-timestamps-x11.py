"""Check the saved Telnet timestamp setting using real X11 input and a TCP peer."""
import json
import socket
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    vault = profile / "vault.json"
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.setblocking(False)
        port = listener.getsockname()[1]
        host = {"id": "clock-telnet", "label": "Clock Telnet", "hostname": "127.0.0.1",
                "protocol": "telnet", "port": port, "telnetPort": port, "tags": [], "username": ""}
        vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": [host]}}))
        with native_window(binary) as ui:
            def bounds(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def host_button():
                return ui.control("button", "Clock Telnet")

            def timestamp_switch():
                rect = bounds(host_button())
                ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2, 3)
                ui.click_control("menu item", "Edit")
                for _ in range(9):
                    rect = bounds(ui.control(None, "Show output timestamps"))
                    assert (rect.width, rect.height) == (44, 24), rect
                    if 55 < rect.y < 720:
                        return rect
                    ui.xdo("mousemove", "--window", ui.window, 1220, 587, "click", "--repeat", 4, 5)
                    time.sleep(.1)
                raise AssertionError("timestamp switch did not scroll into view")

            def saved_value():
                payload = json.loads(vault.read_text())["payload"]
                return payload["hosts"][0].get("showLineTimestamps")

            for key in ("space", "Return", None):
                rect = timestamp_switch()
                ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)
                if key is not None:
                    ui.key(key)
                # The inline editor ends 10 px above the bottom. Its 36 px Save
                # button sits above 12 px of footer padding.
                ui.click(1060, 760)
                ui.wait("host editor closed on Save", lambda: ui.find(None, "Show output timestamps") is None)
                assert saved_value() is (key is None), (key, saved_value())
            ui.click_control("button", "Clock Telnet")

            def accept():
                try:
                    return listener.accept()[0]
                except BlockingIOError:
                    return None

            with ui.wait("real Telnet connection", accept) as peer:
                peer.sendall(b"physical timestamp proof\r\n")
                peer.setblocking(False)
                ui.control("toggle button", "Compose Bar")
                time.sleep(.4)
                ui.click(530, 390)
                ui.type_text("native-wire")
                ui.key("Return")
                data = bytearray()

                def received():
                    try:
                        data.extend(peer.recv(4096))
                    except BlockingIOError:
                        pass
                    return b"native-wire" in data

                ui.wait("actual typed text reached Telnet", received)
            print("Actual X11 editor saved a 44x24 timestamp switch, then a live Telnet server received real typing.", flush=True)


if __name__ == "__main__":
    run_private(exercise, "host-editor-timestamps-x11.py BINARY")
