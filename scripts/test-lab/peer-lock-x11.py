"""Verify a shared lock gate in real X11 windows and local Bash sessions.

Run with the built GPUI binary. The default scenario covers three windows.
NETCATTY_SNIPPET_LOCK_CASE=vault, history, library or runtime selects a two-window scenario.
"""
import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import time

from native_x11 import native_window, run_private

lab = runpy.run_path(str(Path(__file__).with_name("local-reconnect-x11.py")))
phrase = "peer-lock-inside-43"


def seed(profile):
    salt = os.urandom(32)
    key = hashlib.pbkdf2_hmac("sha256", phrase.encode(), salt, 10000)
    settings = {
        "settings": {
            "appLockEnabled": True, "appLockTimeoutMinutes": 0,
            "systemPrefs": {"restorePreviousSession": True, "closeToTray": False},
        },
        "appLockVerifier": {
            "saltB64": base64.b64encode(salt).decode(), "iterations": 10000,
            "verificationHashB64": base64.b64encode(hashlib.sha256(key).digest()).decode(),
        },
    }
    (profile / "settings.json").write_text(json.dumps(settings))
    host = {
        "id": "snapshot-host", "label": "Snapshot host", "hostname": "localhost",
        "username": "", "tags": [], "os": "linux", "protocol": "local", "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(profile),
    }
    payload = {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}
    (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": payload}))


def exercise(binary, profile):
    seed(profile)
    case = os.environ.get("NETCATTY_SNIPPET_LOCK_CASE")
    if case:
        vault = profile / "vault.json"
        initial = json.loads(vault.read_text())
        initial["payload"]["snippets"] = [{"id": "lock-draft", "label": "A lock draft",
                                            "command": "printf draft", "shortkey": "Ctrl + Shift + F9"}]
        initial["shellHistory"] = [{"id": "saved-history-note", "hostId": "snapshot-host",
                                     "sessionId": "history-example", "hostLabel": "Snapshot host",
                                     "timestamp": 1800000000000, "command": "printf history"}]
        vault.write_text(json.dumps(initial))
    with native_window(binary) as ui:
        def xids():
            args = ["xdotool", "search", "--all", "--onlyvisible", "--pid", str(ui.process.pid), "--name", ".*"]
            return set(subprocess.run(args, capture_output=True, text=True).stdout.split())

        def focus(xid):
            ui.window = xid
            ui.xdo("windowraise", xid, "windowfocus", "--sync", xid)
            ui.wait("X11 focus " + xid, lambda: ui.xdo("getwindowfocus") == xid)
            time.sleep(.18)

        def width():
            return int(dict(x.split("=", 1) for x in ui.xdo("getwindowgeometry", "--shell", ui.window).splitlines())["WIDTH"])

        def in_window(name):
            for node in ui.elements():
                if node.get_name() != name:
                    continue
                ancestor = node
                while ancestor and ancestor.get_role_name() != "frame":
                    ancestor = ancestor.get_parent()
                if ancestor and ancestor.get_state_set().contains(ui.atspi.StateType.ACTIVE):
                    return node
            return None

        def click_name(name):
            node = ui.wait("current window named " + name, lambda: in_window(name))
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            assert rect.width > 0 and rect.height > 0, (name, rect)
            ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)

        def gates(count):
            def count_gate():
                return sum(1 for n in ui.elements() if n.get_role_name() == "dialog"
                           and n.get_name() == "Netcatty is locked") == count
            ui.wait(f"{count} simultaneous exposed lock dialogs", count_gate)

        def lock(xid, count):
            focus(xid)
            click_name("Lock Netcatty")
            gates(count)

        def unlock(xid, password=phrase):
            focus(xid)
            click_name("Enter password to unlock")
            ui.key("ctrl+a")
            ui.type_text(password)
            ui.key("Return")

        def marker(label):
            destination = profile / label
            lab["shell_input"](ui, "{ echo $$; tty; pwd -P; } > " + shlex.quote(str(destination)))
            return ui.wait("live PTY " + label, lambda: destination.read_text().splitlines()
                           if destination.exists() and len(destination.read_text().splitlines()) == 3 else None)

        def clone():
            previous = xids()
            lab["tab_action"](ui, "Copy Tab to New Window")
            created = ui.wait("one additional X11 session window", lambda: xids() - previous)
            assert len(created) == 1, created
            new = created.pop()
            focus(new)
            assert width() == 1400
            gates(0)
            return new

        primary = ui.window
        gates(1)
        unlock(primary)
        gates(0)
        lab["open_saved"](ui)
        source = marker("main-pty")
        restore = profile / "session-restore.json"
        def saved_primary():
            snapshot = json.loads(restore.read_text())
            return [(row["tabId"], row.get("title")) for row in snapshot.get("tabs", [])]
        baseline = ui.wait("primary saved session", lambda: saved_primary() if restore.exists() else None)
        first = clone()
        peer_one = marker("first-pty")
        if case:
            def draft_rows():
                return json.loads((profile / "vault.json").read_text())["payload"]["snippets"]

            before = draft_rows()
            focus(primary)
            role = "button"
            previous = "Ctrl + Shift + F9"
            waiting = "Press a key combination..."
            if case == "runtime":
                # Fixed text is consumed as data by a foreground reader owned by the real shell.
                # It is never interpreted by that shell.
                receipt=profile/"input-lines"
                ready=profile/"input-ready"
                lab["shell_input"](ui,"touch "+shlex.quote(str(ready))+" && cat > "+shlex.quote(str(receipt)))
                ui.wait("foreground reader ready",lambda:ready.exists() and receipt.exists())
                expected=b"printf draft\n"
                ui.key("ctrl+shift+F9")
                ui.wait("normal saved shortcut before lock",lambda:receipt.read_bytes()==expected)
                lock(first,2)
                focus(primary)
                click_name("Enter password to unlock")
                ui.wait("lock field owns actual AX focus",lambda:in_window("Enter password to unlock").get_state_set().contains(ui.atspi.StateType.FOCUSED))
                ui.key("ctrl+shift+F9")
                gates(2)
                assert receipt.read_bytes()==expected and draft_rows()==before
                unlock(primary)
                gates(0)
                ui.click(640,410)
                ui.key("ctrl+shift+F9")
                ui.wait("first input after unlock delivered just once",lambda:receipt.read_bytes()==expected*2)
                ui.key("ctrl+c")
                assert marker("main-after-unlock")==source
                print("Ordinary saved shortcut reached the foreground reader before and after locking; both locked windows retained their gates and reader byte count. Same Bash PID/PTY.",flush=True)
                return
            elif case == "vault":
                ui.click(18,22)
                ui.click_control("button","Scripts")
                ui.control("entry","Search scripts...")
                ui.click(350,208)
                ui.control("entry","Snippet description")
                role = "toggle button"
                def visible():
                    rect = ui.control(role,previous).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    if 75 < rect.y and rect.y+rect.height < 705:
                        return rect
                    ui.xdo("mousemove","--window",ui.window,1135,665,"click","--repeat",3,5 if rect.y>665 else 4)
                rect=ui.wait("visible Vault shortcut",visible)
                ui.click(rect.x+rect.width//2,rect.y+rect.height//2)
            elif case == "history":
                ui.click_control("button","Open SFTP")
                ui.click_control("button","History")
                ui.click_control("page tab","Global")
                action=ui.control("button","Save as snippet")
                rect=action.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(rect.x+rect.width//2,rect.y+rect.height//2)
                ui.control("dialog","New Snippet")
                previous="Click to set shortcut"
                ui.click_control(role,previous)
            elif case == "library":
                ui.open_menu(252,345,"Run Script / Snippet")
                ui.click_control("menu item","Run Script / Snippet")
                ui.click_control("button","Library")
                pos=ui.control("button","Library").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.open_menu(pos.x+72,pos.y+76,"Edit")
                ui.click_control("menu item","Edit")
                ui.control("dialog","Edit Snippet")
                ui.click_control(role,previous)
            else:
                raise ValueError(case)
            def focus_lock_password():
                focus(primary)
                ui.wait("password has keyboard focus in the recorder window", lambda:
                        in_window("Enter password to unlock").get_state_set().contains(ui.atspi.StateType.FOCUSED))

            def arm_again():
                if case == "vault":
                    rect = ui.wait("original Vault shortcut visible", visible)
                    ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
                else:
                    ui.click_control(role, previous)
                ui.control(role, waiting)

            ui.control(role, waiting)
            lock(first, 2)
            assert draft_rows() == before
            focus_lock_password()
            ui.type_text(phrase)
            ui.key("Return")
            gates(0)
            ui.control(role, previous)
            assert draft_rows() == before
            print(case, "same-window Enter retained the stored shortcut and ended recording", flush=True)

            arm_again()
            lock(first, 2)
            unlock(first)
            gates(0)
            focus(primary)
            ui.control(role, waiting)
            assert draft_rows() == before
            print(case, "a different window's Enter left this recorder waiting", flush=True)

            lock(first, 2)
            focus_lock_password()
            ui.type_text("incorrect-test-password")
            ui.key("Return")
            ui.wait("rejected password was reported in the submitting window", lambda: in_window("Incorrect lock password."))
            gates(2)
            assert draft_rows() == before
            unlock(first)
            gates(0)
            focus(primary)
            ui.control(role, previous)
            assert draft_rows() == before
            print(case, "rejected local Enter ended recording before the other window unlocked", flush=True)

            arm_again()
            lock(first, 2)
            focus_lock_password()
            click_name("Enter password to unlock")
            unlock(first)
            gates(0)
            focus(primary)
            ui.control(role, previous)
            assert draft_rows() == before
            print(case, "a pointer click in the locked recorder window ended recording", flush=True)
            focus(first)
            assert marker("peer-after-unlock")==peer_one
            print("After unlock the peer accepted input in its original Bash PID and PTY.",flush=True)
            return
        second = clone()
        peer_two = marker("second-pty")
        assert len({t[0] for t in (source, peer_one, peer_two)}) == 3
        assert len({t[1] for t in (source, peer_one, peer_two)}) == 3
        assert all(t[2] == str(profile) for t in (source, peer_one, peer_two))
        print("3 full windows and independent live PTYs", [(w,p[:2]) for w,p in zip([primary,first,second],[source,peer_one,peer_two])],flush=True)
        lock(primary, 3)
        unlock(second, "wrong-credentials")
        ui.wait("incorrect-password feedback in the submitting peer",
                lambda: in_window("Incorrect lock password."))
        gates(3)
        unlock(first)
        gates(0)
        print("wrong third-window password retained 3 gates; correct first-peer password cleared all", flush=True)
        assert marker("first-after-unlock") == peer_one
        focus(primary)
        ui.request_close()
        ui.wait("primary closed with both peer XIDs intact", lambda: xids() == {first,second})
        ui.wait("primary PTY destroyed", lambda: not Path("/proc",source[0]).exists())
        assert len(ui.pty_masters()) == 2
        lock(first,2)
        unlock(second)
        gates(0)
        assert marker("second-after-main-close") == peer_two
        print("primary XID and PTY closed, first peer locked and second unlocked both", flush=True)
        ui.request_close()
        ui.wait("second peer closed with first intact", lambda: xids() == {first})
        ui.wait("second PTY destroyed", lambda: not Path("/proc",peer_two[0]).exists())
        assert len(ui.pty_masters()) == 1
        lock(first,1)
        unlock(first)
        gates(0)
        assert marker("first-final") == peer_one
        assert saved_primary() == baseline, (saved_primary(),baseline)
        print("last peer locked, unlocked and accepted input on its original live PTY; primary restore retained", flush=True)
        ui.request_close()


if __name__ == "__main__":
    run_private(exercise, "peer-lock-x11.py PATH_TO_BINARY")
