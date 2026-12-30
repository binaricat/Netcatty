"""Open the recorded remote upload target in the current local terminal's SFTP sidebar."""

import time


def history(host):
    now = int(time.time() * 1000)
    return {
        "version": 1,
        "tasks": [
            {
                "id": "proof-rec",
                "fileName": "sidebar-proof.txt",
                "sourcePath": "/tmp/sidebar-proof.txt",
                "targetPath": "/home/nctclone/sidebar-proof.txt",
                "sourceConnectionId": "local",
                "sourceHostLabel": "Local",
                "targetConnectionId": "old-proof",
                "targetHostId": host["id"],
                "targetHostLabel": host["label"],
                "direction": "upload",
                "status": "completed",
                "progress": 100,
                "totalBytes": 4,
                "transferredBytes": 4,
                "speed": 0,
                "startTime": now - 300,
                "endTime": now,
            }
        ],
    }


def access(ui, profile):
    ui.key("ctrl+shift+t")
    ui.wait("local terminal opened", lambda: len(ui.pty_masters()) == 1)
    probe = profile / "same-shell"

    def local_marker(label):
        ui.click(260, 400)
        ui.type_text(f"echo {label}-$$ >> '{probe}'")
        ui.key("Return")
        ui.wait(
            "source local PTY answered " + label,
            lambda: probe.is_file() and (label + "-") in probe.read_text(),
        )
        return int(probe.read_text().splitlines()[-1].split("-")[1])

    pid = local_marker("before")
    anchor = ui.control("button", "AI Assistant")
    bounds = anchor.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(bounds.x + bounds.width // 2 - 30, bounds.y + bounds.height // 2)
    ui.control(None, "File Transfers")

    def select():
        node = next(
            (
                n
                for n in ui.elements()
                if n.get_name().startswith("Completed")
                and n.get_role_name() in ("button", "page tab")
            ),
            None,
        )
        return node

    tab = ui.wait("Completed transfer history tab", select)
    r = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(r.x + r.width // 2, r.y + r.height // 2)
    ui.click_control("button", "Open target folder")

    def verify():
        assert local_marker("after") == pid
        assert ui.find("button", "Close panel")
        print("Same local PTY still handles first input after dismiss", pid, flush=True)

    return verify


def established(docker, container):
    data = docker(
        "exec", container, "sh", "-c", "cat /proc/net/tcp /proc/net/tcp6"
    ).splitlines()
    sockets = set()
    for line in data:
        fields = line.split()
        if len(fields) > 4 and fields[1].endswith(":0016") and fields[3] == "01":
            sockets.add((fields[1], fields[2]))
    return sockets
