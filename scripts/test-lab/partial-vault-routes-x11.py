"""Create the first proxy or saved forwarding rule after a second window saves notes."""
import json
import os
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    route = os.environ["NETCATTY_FIRST_ROUTE"]
    assert route in ("proxy", "forward")
    path = profile / "vault.json"
    host = {"id": "forward", "label": "Nearest SSH", "hostname": "127.0.0.1",
            "protocol": "ssh", "port": 22, "username": "test", "tags": [], "os": "linux"}
    path.write_text(json.dumps({"schemaVersion": 1, "payload": {
        "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0
    }}))
    (profile / "settings.json").write_text(json.dumps({"settings": {"netcatty_pf_prefer_form_mode_v1": True}}))
    collection, page, ready = ("proxyProfiles", "Proxies", ("entry", "Search proxies...")) if route == "proxy" else (
        "portForwardingRules", "Port Forwarding", ("button", "Start all")
    )
    saved = lambda: json.loads(path.read_text())["payload"]
    start = ("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
    with native_window(binary) as ui:
        ui.control(*start)
        ui.click_control("button", page)
        ui.control(*ready)

        def write(node, value):
            box = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(box.x + box.width // 2, box.y + box.height // 2)
            ui.key("ctrl+a")
            ui.type_text(value)

        if route == "proxy":
            ui.click(285, 76)  # Add Proxy in the private 1280×800 Vault.
            write(ui.control("entry", "e.g. HTTP Proxy"), "First HTTP")
            write(ui.control("entry", "127.0.0.1"), "localhost")
            submit = (1060, 766)
        else:
            time.sleep(.35)
            ui.click(290, 76)
            time.sleep(.35)
            ui.click(310, 130)  # Local Forwarding in the New Forwarding menu.
            write(ui.control("entry", "e.g. Database Tunnel"), "First forward")
            write(ui.control("entry", "8080"), "23127")
            ui.xdo("mousemove", "--window", ui.window, 1100, 565, "click", "--repeat", 8, "5")
            ui.wait("host selector scrolled into view", lambda: ui.control("button", "Select a host").get_component_iface()
                    .get_extents(ui.atspi.CoordType.WINDOW).y < 600)
            write(ui.control("entry", "5432"), "23456")
            addresses = [n for n in ui.elements() if n.get_role_name() == "entry" and n.get_name() == "127.0.0.1"]
            assert len(addresses) == 2
            write(max(addresses, key=lambda n: n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).y), "localhost")
            ui.click_control("button", "Select a host")
            ui.click_control("list item", "Nearest SSH")
            ui.control("button", "Select a host")
            submit = (1060, 724)

        with native_window(binary) as peer:
            peer.control(*start)
            peer.click_control("button", "Notes")
            peer.click_control("button", "New Note")
            peer.wait("another window saved its note", lambda: saved().get("notes"))
            assert collection not in saved()
            ui.xdo("windowraise", ui.window, "windowfocus", "--sync", ui.window)
            ui.click(*submit)
            rows = ui.wait("first " + collection + " entry saved", lambda: saved().get(collection))
            assert len(rows) == 1 and len(saved()["notes"]) == 1
            if route == "proxy":
                assert rows[0]["label"] == "First HTTP" and rows[0]["config"]["host"] == "localhost"
                assert rows[0]["config"]["type"] == "http"
            else:
                row = rows[0]
                assert (row["label"], row["localPort"], row["remoteHost"], row["remotePort"], row["hostId"]) == (
                    "First forward", 23127, "localhost", 23456, "forward"
                )

    with native_window(binary) as ui:
        ui.control(*start)
        ui.click_control("button", page)
        ui.control(*ready)
        assert saved()[collection] == rows and len(saved()["notes"]) == 1
    print(route, "first saved record and independent note survived cold restart", flush=True)


if __name__ == "__main__":
    run_private(exercise, __doc__)
