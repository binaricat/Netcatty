"""Check that physical snippet shortcut keys run only in the focused live terminal."""

import json
import os
from pathlib import Path
import runpy
import shlex
import time

from native_x11 import native_window, run_private


def exercise(binary, profile, scheme):
    marker = profile / f"markers-{scheme}"
    ready = profile / f"bash-{scheme}"
    interrupted = profile / f"interrupt-ready-{scheme}"
    slept = profile / f"completed-sleep-{scheme}"
    quote = lambda path: shlex.quote(str(path))

    def snippet(identifier, key, **options):
        return {"id": identifier, "label": identifier, "shortkey": key,
                "command": f"printf '%s:%d\\n' {identifier} \"$$\" >> {quote(marker)}", **options}

    snippets = [
        snippet("first", "Ctrl + Shift + F9"),
        snippet("duplicate", "Shift + Ctrl + F9"),
        snippet("draft", "Ctrl + Shift + F10", noAutoRun=True),
        snippet("search", "Ctrl + F"),
        snippet("quick", "Ctrl + J"),
        snippet("interrupt", "Ctrl + C"),
        {"id": "parameters", "label": "With variable", "shortkey": "Ctrl + Shift + F11",
         "command": f'printf "%s:%d\\n" "{{{{word:default}}}}" "$$" >> {quote(marker)}'},
    ]
    paced = os.environ.get("NETCATTY_SNIPPET_PACED")
    if paced:
        completed = profile / "completed-paced-lines"
        def note(label):
            return f'printf "%s:%s\\n" {label} "$$" >> {quote(marker)}'
        commands = [note("first") + "; sleep 5 && " + note("uninterrupted")]
        commands.extend(note(f"later-{n}") for n in range(1, 7))
        normal = [f'printf "%s:%s:%s\\n" {n} "$$" "$EPOCHREALTIME" >> {quote(completed)}'
                  for n in range(1, 4)]
        snippets = [
            {"id": "paced", "label": "Paced Bash", "shortkey": "Ctrl + Shift + F9",
             "multiLineRunMode": "lineDelay", "command": "\n".join(commands)},
            {"id": "paced-normal", "label": "Completed paced Bash", "shortkey": "Ctrl + Shift + F10",
             "multiLineRunMode": "lineDelay", "command": "\n".join(normal)},
        ]
    (profile / "vault.json").write_text(json.dumps({
        "schemaVersion": 1, "payload": {"snippets": snippets, "hosts": [], "keys": []},
    }))
    (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": scheme}}))
    (profile / "session-restore.json").write_text(json.dumps({
        "tabs": [{"tabId": "shortcut-runtime", "title": "Live shortcut Bash", "protocol": "local",
                  "address": "localhost", "localShell": "/bin/bash", "localShellArgs": ["--noprofile", "--norc"]}],
        "activeTabId": "shortcut-runtime", "workspaces": {}, "savedAtMs": 0,
    }))

    def lines():
        return marker.read_text().splitlines() if marker.exists() else []

    with native_window(binary) as ui:
        ui.wait("local Bash PTY", ui.pty_masters)
        ui.click(350, 360)

        def send(command):
            ui.xdo("type", "--clearmodifiers", "--delay", 1, "--", command)
            ui.key("Return")

        send(f'test -n "$BASH_VERSION" && printf %d "$$" > {quote(ready)}')
        pid = ui.wait("live Bash wrote its PID", lambda: ready.read_text() if ready.exists() else None)
        if paced:
            peer = None
            if paced == "broadcast":
                ui.key("ctrl+shift+d")
                ui.wait("second independent local Bash",lambda: len(ui.pty_masters()) == 2)
                ui.click(950, 300)
                peerfile = profile / "peer-pid"
                send(f'printf %s "$$" > {quote(peerfile)}')
                peer = ui.wait("right shell identity",lambda: peerfile.read_text() if peerfile.exists() else None)
                assert peer != pid
                ui.click(260, 300)
                ui.open_menu(260,300,"Broadcast Input")
                ui.click_control("menu item","Broadcast Input")
                ui.click(260,300)
            ui.key("ctrl+shift+F9")
            first = {"first:"+pid} | ({"first:"+peer} if peer else set())
            ui.wait("first saved line ran in each intended Bash",lambda:first.issubset(lines()))
            before=lines()
            ui.key("ctrl+c")
            time.sleep(2.1)
            send(f'printf "%s:%s\\n" manual "$$" >> {quote(marker)}')
            manual = {s.replace("first:","manual:") for s in first}
            ui.wait("interrupted shells still accept manual input", lambda:manual.issubset(lines()))
            after=lines()
            print(paced,"first",before,"after physical Ctrl+C",after,flush=True)
            assert sorted(after)==sorted(first | manual), after
            recipients = [pid, peer] if peer else [pid]
            ui.key("ctrl+shift+F10")

            def completed_entries():
                rows = completed.read_text().splitlines() if completed.exists() else []
                return rows if len(rows) >= 3 * len(recipients) else None

            rows = ui.wait("all uninterrupted paced lines ran", completed_entries)
            assert len(rows) == 3 * len(recipients), rows
            updates = [row.split(":") for row in rows]
            for recipient in recipients:
                shell_rows = [row for row in updates if row[1] == recipient]
                assert [number for number, _, _ in shell_rows] == ["1", "2", "3"], shell_rows
                times = [float(stamp) for _, _, stamp in shell_rows]
                assert all(right - left >= .2 for left, right in zip(times, times[1:])), times
            print("Uninterrupted rows around 250 ms apart", rows, flush=True)
            return
        expected = []

        def written(identifier):
            expected.append(f"{identifier}:{pid}")
            ui.wait(f"same Bash wrote {identifier}", lambda: len(lines()) >= len(expected))
            assert lines() == expected

        ui.key("ctrl+shift+F9")
        written("first")
        ui.key("ctrl+shift+F10")
        time.sleep(.35)
        assert lines() == expected
        ui.key("Return")
        written("draft")
        ui.key("ctrl+f")
        written("search")
        ui.key("ctrl+j")
        if scheme == "pc":
            ui.control("dialog", "Quick Switcher")
            assert lines() == expected
            ui.key("Escape")
            ui.wait("Quick Switch closed", lambda: not ui.find("dialog", "Quick Switcher"))
            ui.click(350, 360)
        else:
            written("quick")
            assert not ui.find("dialog", "Quick Switcher")

        send(f'touch {quote(interrupted)}; sleep 3 && touch {quote(slept)}')
        ui.wait("Bash started interruptible foreground command", interrupted.exists)
        ui.key("ctrl+c")
        ui.key("ctrl+shift+F9")
        written("first")
        assert not slept.exists(), "Ctrl+C must interrupt before running a historical snippet"

        ui.key("ctrl+shift+F11")
        dialog = ui.control("dialog", "Snippet variables")
        bounds = dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        assert bounds.width == 520
        print("Snippet variables dialog width", bounds.width, flush=True)
        ui.control("entry", "Default: default")
        ui.key("Escape")
        ui.wait("variable dialog closed", lambda: not ui.find("entry", "Default: default"))
        assert lines() == expected
        ui.key("ctrl+shift+F9")
        time.sleep(.3)
        assert lines() == expected
        ui.click(350, 360)
        ui.key("ctrl+shift+F11")
        ui.control("entry", "Default: default")
        ui.key("ctrl+a")
        ui.type_text("shortcut-value")
        ui.key("Return")
        written("shortcut-value")

        ui.click_control("toggle button", "Compose Bar")
        edit = ui.wait("editable Compose field", lambda: next((node for node in ui.elements()
            if node.get_role_name() in {"text", "entry"}
            and node.get_state_set().contains(ui.atspi.StateType.EDITABLE)), None))
        rect = edit.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
        ui.key("ctrl+shift+F9")
        time.sleep(.3)
        assert lines() == expected
        ui.click(350, 360)
        ui.key("ctrl+shift+F9")
        written("first")
        print(scheme, "actual Bash", pid, "ran", expected, flush=True)


def remote(binary, profile):
    lab = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
    docker = lab["docker"]
    with lab["openssh"]() as (server, port, _, password):
        host = {"id": "shortcut-ssh", "label": "Shortcut proof SSH", "protocol": "ssh", "hostname": "127.0.0.1",
                "username": "nctclone", "port": port, "authMethod": "password", "password": password,
                "autoOpenSftpPanel": False, "tags": [], "os": "linux"}
        snippet = {"id": "shortcut-sh", "label": "Record actual SSH TTY", "shortkey": "Ctrl + Shift + F9",
                   "command": "tty >> /tmp/snippet-shortcut-ttys"}
        paced = {
            "id": "shortcut-ssh-paced", "label": "SSH paced lines", "shortkey": "Ctrl + Shift + F10",
            "multiLineRunMode": "lineDelay", "command": "\n".join([
                "tty > /tmp/snippet-paced-first; sleep 5 && tty > /tmp/snippet-paced-uninterrupted",
                "tty >> /tmp/snippet-paced-later",
                "tty >> /tmp/snippet-paced-later",
            ]),
        }
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [snippet, paced],
        }}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "hotkeyScheme": "pc", "terminalSettings": {"verifyHostKeys": False},
        }}))

        def tty_sessions():
            log = docker("exec", server, "cat", "/tmp/remote-copy-sshd.log")
            return log.count("Starting session: shell")

        def read(path):
            return docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", path)

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("saved SSH host filter", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            time.sleep(.2)
            ui.key("Return")
            ui.wait("first OpenSSH session", lambda: tty_sessions() == 1)
            ui.click(350, 300)
            ui.key("ctrl+shift+d")
            ui.wait("second OpenSSH session", lambda: tty_sessions() == 2)

            def terminal_tty(side, x):
                path = f"/tmp/snippet-shortcut-{side}"
                ui.click(x, 300)
                ui.type_text(f"tty > {path}")
                ui.key("Return")
                return ui.wait(f"{side} shell wrote its own TTY", lambda: read(path))

            left = terminal_tty("left", 260)
            right = terminal_tty("right", 950)
            assert left != right and left.startswith("/dev/pts/") and right.startswith("/dev/pts/")
            expected = []
            for x, tty in [(950, right), (260, left), (950, right)]:
                ui.click(x, 300)
                ui.key("ctrl+shift+F9")
                expected.append(tty)
                rows = ui.wait("focused SSH shell ran the saved snippet", lambda: (
                    records if len(records := read("/tmp/snippet-shortcut-ttys").splitlines()) >= len(expected) else None
                ))
                assert rows == expected, (expected, rows)
            print("Physical stored shortcut ran in the right, left and right SSH PTYs", expected, flush=True)
            ui.key("ctrl+shift+F10")
            ui.wait("focused remote shell entered the first paced line", lambda: read("/tmp/snippet-paced-first") == right)
            ui.key("ctrl+c")
            time.sleep(1.0)
            ui.type_text("tty > /tmp/snippet-paced-manual")
            ui.key("Return")
            ui.wait("same SSH shell accepted manual input", lambda: read("/tmp/snippet-paced-manual") == right)
            assert not read("/tmp/snippet-paced-uninterrupted") and not read("/tmp/snippet-paced-later")
            print("Physical Ctrl+C stopped the paced snippet in SSH PTY", right, flush=True)


def verify(binary, profile):
    if os.environ.get("NETCATTY_SNIPPET_RUNTIME_SSH") == "1":
        remote(binary, profile)
        return
    if os.environ.get("NETCATTY_SNIPPET_PACED"):
        exercise(binary,profile,"pc")
        return
    for scheme in ("pc", "disabled"):
        exercise(binary, profile, scheme)


if __name__ == "__main__":
    run_private(verify, __doc__)
