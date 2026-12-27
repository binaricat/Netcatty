"""Exercise the prompt setting in a real native window and read the local and OpenSSH terminal buffers through selection."""
import json
import runpy
import subprocess
from pathlib import Path
from shlex import quote

from native_x11 import native_window, run_private

SSH = runpy.run_path(str(Path(__file__).with_name("session-cwd-x11.py")))
LABEL = "Prompt on a new line"
PROMPT = "demo@box:/fixture$"


def toggle(ui, expected, settings_file, label=LABEL, field="forcePromptNewLine"):
    main = ui.window

    def settings_window():
        result = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                 str(ui.process.pid), "--name", "Settings"], capture_output=True, text=True)
        return next(iter(result.stdout.splitlines()), None)

    ui.key("ctrl+comma")
    ui.window = ui.wait("Settings window", settings_window)
    ui.xdo("windowfocus", "--sync", ui.window)
    ui.control("frame", "netcatty Settings")
    ui.click(83, 84)
    search = ui.control("entry", "Search settings…")
    ui.type_text(label)
    ui.wait("search input", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
    ui.key("Return")
    def focused_switch():
        node = ui.find(None, label)
        return node if node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED) else None
    switch = ui.wait("focused " + label, focused_switch)
    track = switch.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    assert (track.width, track.height) == (36, 20), (label, track.width, track.height)
    states = switch.get_state_set()
    active = states.contains(ui.atspi.StateType.CHECKED) or states.contains(ui.atspi.StateType.PRESSED)
    assert active != expected, (switch.get_role_name(), [str(state) for state in states.get_states()])
    if label == LABEL:
        ui.key("space")
    else:
        ui.click(track.x + track.width // 2, track.y + track.height // 2)
    ui.wait("saved toggle", lambda: json.loads(settings_file.read_text())["settings"]["terminalSettings"]
            .get(field) is expected)
    ui.request_close()
    ui.wait("Settings closed", lambda: not settings_window())
    assert json.loads(settings_file.read_text())["settings"]["terminalSettings"][field] is expected
    ui.window = main
    ui.xdo("windowfocus", "--sync", main)


def observe(ui, description, matches):
    latest = []
    def read():
        nonlocal latest
        # The saved select-word right-click action selects the full terminal buffer.
        ui.click(640, 350, 3)
        result = subprocess.run(["xclip", "-selection", "clipboard", "-out"],
                                capture_output=True, text=True, timeout=5)
        latest = [line.rstrip() for line in result.stdout.rstrip().splitlines()]
        return latest if matches(latest) else None
    try:
        rows = ui.wait(description, read)
    except AssertionError as exc:
        raise AssertionError(f"{description}: {latest[-8:]!r}") from exc
    ui.click(500, 350)
    return rows


def probe(ui, enabled, marker_path, completed):
    tag = Path(marker_path).name
    expected = "lowercase-" + tag
    terminated = "mixed-" + tag

    def send(command):
        ui.type_text(command)
        ui.key("Return")


    # A PTY master or a Bash rc-file marker can appear before the prompt is in the window.
    observe(ui, "live shell prompt before setup", lambda rows: rows and rows[-1].endswith(("$", "#")))
    ui.click(500, 350)
    ui.key("ctrl+l")
    send("PS1='demo@box:/fixture$ '; printf ready > " + quote(str(marker_path)))
    ui.wait("shell received the setup command", completed)
    observe(ui, "the new Bash prompt reached the terminal", lambda lines: lines and lines[-1] == PROMPT
            and any(str(marker_path) in line for line in lines))
    send(f"printf 'LOWERCASE-{tag.upper()}' | tr A-Z a-z")
    rows = observe(ui, "unterminated output and exact following prompt", lambda lines: lines and
                   (lines[-1] == expected + PROMPT or lines[-2:] == [expected, PROMPT]))
    print("forcePromptNewLine =", enabled, "unterminated", rows[-2:], flush=True)
    if enabled:
        assert rows[-2:] == [expected, PROMPT], rows
    else:
        assert rows[-1] == expected + PROMPT, rows
    send(rf"printf '%s\n' MIXED-{tag.upper()} | tr A-Z a-z")
    rows = observe(ui, "newline-terminated output and prompt", lambda lines: lines[-2:] == [terminated, PROMPT])
    print("terminated", rows[-2:], flush=True)


def exercise(binary, profile):
    settings_file = profile / "settings.json"
    settings_file.write_text(json.dumps({"settings": {"terminalSettings": {"copyOnSelect": True, "rightClickBehavior": "select-word", "verifyHostKeys": False}}}))
    tab = {"tabId": "shell", "title": "Prompt fixture", "protocol": "local", "address": "localhost",
           "localShell": "/bin/bash", "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(profile)}
    restore = profile / "session-restore.json"
    restore.write_text(json.dumps({"activeTabId": "shell", "tabs": [tab], "savedAtMs": 0}))
    with native_window(binary) as ui:
        ui.control("frame", "Prompt fixture")
        ttys = ui.wait("one live bash PTY", lambda: ui.pty_masters() if len(ui.pty_masters()) == 1 else None)
        for step, enabled in enumerate((False, True, False)):
            if step:
                toggle(ui, enabled, settings_file)
            marker = profile / f"local-{step}"
            probe(ui, enabled, marker, marker.exists)
            assert ui.pty_masters() == ttys
        toggle(ui, True, settings_file)
        # The Behavior switches share their focus and accessible checked state.
        toggle(ui, False, settings_file, "Copy on select", "copyOnSelect")
        toggle(ui, True, settings_file, "Copy on select", "copyOnSelect")
        print("Copy on select also reopened with the saved state", flush=True)

    restore.unlink(missing_ok=True)
    with SSH["openssh"]() as (container, port, password):
        host = {"id": "prompt-ssh", "protocol": "ssh", "label": "Prompt SSH", "hostname": "127.0.0.1",
                "port": port, "username": "cwdtest", "password": password, "authMethod": "password",
                "tags": [], "os": "linux"}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        SSH["docker"]("exec", "-i", container, "sh", "-eu", input=r"""printf '%s\n' 'printf ready > /tmp/logged-in' > /tmp/netcatty-prompt.bashrc
printf '%s\n' 'exec /bin/bash --noprofile --rcfile /tmp/netcatty-prompt.bashrc -i' >> /home/cwdtest/.profile
""")
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            SSH["open_host"](ui, "Prompt SSH")
            def remote_ready(path):
                return SSH["docker"]("exec", container, "sh", "-c", f"cat {path} 2>/dev/null || true") == "ready"
            ui.wait("real SSH login shell", lambda: remote_ready("/tmp/logged-in"))
            probe(ui, True, "/tmp/finished", lambda: remote_ready("/tmp/finished"))
            toggle(ui, False, settings_file)
            probe(ui, False, "/tmp/finished2", lambda: remote_ready("/tmp/finished2"))


if __name__ == "__main__":
    run_private(exercise, __doc__)
