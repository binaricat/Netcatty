"""Exercise editor placement and input while the disposable OpenSSH server holds an actual write."""
from contextlib import contextmanager
import hashlib
import re
from pathlib import Path
import subprocess
import time


def pending_editor(ui, container, path, source, docker, copy_contents):
    file_name = Path(path).name
    main = ui.window
    prefix = source + "-pending"

    def server_hash():
        return docker("exec", container, "sha256sum", path).split()[0]

    def check_disk(body):
        expected = hashlib.sha256(body.encode()).hexdigest()
        ui.wait("remote file has exact bytes", lambda: server_hash() == expected)

    def write_operations():
        lines = docker("exec", container, "cat", "/tmp/netcatty-sftp-requests.log").splitlines()
        return [line for line in lines if f'open "{path}"' in line and "WRITE" in line]

    def reads():
        lines = docker("exec", container, "cat", "/tmp/netcatty-sftp-requests.log").splitlines()
        return sum(f'open "{path}"' in line and "flags READ" in line for line in lines)

    def completed_write_events():
        lines = docker("exec", container, "cat", "/tmp/netcatty-sftp-requests.log").splitlines()
        events = []
        for line in lines:
            if f'open "{path}"' in line and "WRITE" in line:
                events.append("open")
            elif f'close "{path}"' in line and re.search(r"written [1-9]\d*", line):
                events.append(int(line.rsplit("written ", 1)[1]))
        return events

    @contextmanager
    def held_write():
        pids = docker("exec", container, "ps", "-C", "sftp-server", "-o", "pid=").split()
        assert pids and all(pid.isdecimal() for pid in pids)
        docker("exec", container, "kill", "-STOP", *pids)
        try:
            assert all(docker("exec", container, "ps", "-p", p, "-o", "stat=").startswith("T") for p in pids)
            yield
        finally:
            docker("exec", container, "kill", "-CONT", *pids)

    def document(value, focused=False):
        for node in ui.elements():
            if (node.get_role_name() == "entry" and node.get_text_iface()
                    and ui.atspi.Text.get_text(node, 0, -1) == value
                    and (not focused or node.get_state_set().contains(ui.atspi.StateType.FOCUSED))):
                rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                if rect.width > 0 and rect.height > 0:
                    return rect

    def focus(body):
        rect = ui.wait("visible editor document with exact contents", lambda: document(body))
        ui.click(rect.x + min(40, rect.width // 2), rect.y + min(12, rect.height // 2))
        ui.wait("correct editor focused", lambda: document(body, focused=True))

    def edit(before, after):
        focus(before)
        copy_contents(ui, before)
        ui.type_text(after)
        ui.wait("new draft in focused editor", lambda: document(after, focused=True))

    def windows():
        return ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").split()

    def locked_input(draft):
        focus(draft)
        ui.key("End")
        ui.type_text("BLOCKED_TYPING")
        subprocess.run(["xclip", "-selection", "clipboard", "-in"], input="BLOCKED_PASTE", text=True,
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        ui.key("ctrl+v")
        ui.key("ctrl+s")
        time.sleep(.18)
        assert document(draft), "pending write failed to protect the editor contents"

    def assert_title(title):
        ui.wait("OS title " + title, lambda: ui.xdo("getwindowname", ui.window) == title)

    initial = subprocess.check_output(["docker", "exec", container, "cat", path], text=True)
    for placement in ("modal", "tab", "window"):
        draft = prefix + "-" + placement
        edit(initial, draft)
        action = {"modal": "Maximize", "tab": "Open in editor window", "window": "Dock to main window"}[placement]
        before = len(write_operations())
        baseline_events = len(completed_write_events())
        prior_reads = reads()
        with held_write():
            ui.key("ctrl+s")
            locked_input(draft)
            ui.click_control("button", action)
            if placement == "modal":
                ui.click(control[0] + 32, control[1])
                assert ui.find("page tab", file_name) is None
            time.sleep(.15)
            assert len(windows()) == (2 if placement == "window" else 1)
            assert document(draft)
            check_disk(initial)
            assert len(write_operations()) == before
            if placement == "tab":
                rect = ui.control("page tab", file_name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.open_menu(rect.x + 20, rect.y + rect.height // 2, "Open in editor window")
                ui.click_control("menu item", "Open in editor window")
                popup = ui.wait("new window before the original write finishes",
                                lambda: next((win for win in windows() if win != main), None))
                ui.window = popup
                ui.xdo("windowraise", popup, "windowfocus", "--sync", popup)
                assert_title("* " + file_name)
                newer = draft + "-new-window"
                edit(draft, newer)
                check_disk(initial)
                if source == "dual":
                    docker("exec", container, "chmod", "0444", path)
                ui.key("ctrl+s")
                locked_input(newer)
        if placement == "tab":
            if source == "sidebar":
                check_disk(newer)
                ui.wait("two non-overlapping writes for the same remote file", lambda:
                        completed_write_events()[baseline_events:] == ["open", len(draft.encode()), "open", len(newer.encode())])
            else:
                ui.wait("write permission failure", lambda: any(
                    n.get_role_name() in ("alert", "status bar") and "permission" in (n.get_name() or "").lower()
                    for n in ui.elements()))
                check_disk(initial)
                assert_title("* " + file_name)
                focus(newer)
                ui.request_close()
                time.sleep(.2)
                assert popup in windows()
                # Click outside the unsaved-changes dialog to cancel the close.
                ui.click(10, 120)
                focus(newer)
                docker("exec", container, "chmod", "0644", path)
                ui.key("ctrl+s")
                check_disk(newer)
                assert len(write_operations()) == before + 2
            assert_title(file_name)
            initial = newer
        else:
            check_disk(draft)
            assert len(write_operations()) == before + 1
            if placement == "modal":
                ui.control("status bar", "Saved successfully")
                ui.wait("modal toolbar clear", lambda: not ui.find("status bar", "Saved successfully"))
                ui.click(*control)
                ui.control("page tab", file_name)
            else:
                assert_title(file_name)
                ui.request_close()
                ui.wait("clean detached window closed", lambda: windows() == [main])
            initial = draft
        assert reads() == prior_reads, "unexpected second SFTP read while transferring the open draft"
        print(source, placement, "confirmed stopped SFTP write, guarded input/toolbar, and remote SHA", server_hash(), flush=True)
