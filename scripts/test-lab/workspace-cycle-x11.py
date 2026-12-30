"""Check PC tab cycling and raw input routing with three local tabs on Linux."""
import json
from shlex import quote

from native_x11 import native_window, run_private


def exercise(binary, profile):
    tabs = [{"tabId": name, "title": name, "protocol": "local", "address": "localhost",
             "localShell": "/bin/sh"} for name in ("first", "middle", "last")]
    archive = profile / "session-restore.json"
    archive.write_text(json.dumps({"tabs": tabs, "activeTabId": "first", "savedAtMs": 0}))
    (profile / "settings.json").write_text(json.dumps({"settings": {
        "hotkeyScheme": "pc", "shellOnlyTabNumberShortcuts": True,
        "customKeyBindings": {"next-tab": {"extra": [{"pc": "Ctrl + Shift + J"}]}},
    }}))
    with native_window(binary) as ui:
        ui.wait("three terminals", lambda: len(ui.pty_masters()) == 3)
        ui.control("toggle button", "Compose Bar")
        inputs = {}

        def record(name):
            path = profile / (name + "-input")
            ui.type_text("stty raw -echo && exec cat > " + quote(str(path)))
            ui.key("Return")
            ui.wait(name + " raw recorder", path.is_file)
            inputs[name] = b""

        def marker(name, key):
            ui.key(key)
            inputs[name] += key.encode()

            def received():
                actual = {k: (profile / (k + "-input")).read_bytes() for k in inputs}
                assert all(inputs[k].startswith(v) for k, v in actual.items()), (actual, inputs)
                return actual == inputs

            ui.wait(name + " received first key", received)

        def cycle(chord, name):
            ui.key(chord)
            ui.wait(chord + " selects " + name, lambda: json.loads(archive.read_text())["activeTabId"] == name)

        record("first")
        cycle("ctrl+Tab", "middle")
        record("middle")
        cycle("ctrl+Tab", "last")
        record("last")
        cycle("ctrl+Tab", "first")
        marker("first", "a")
        cycle("ctrl+shift+Tab", "last")
        marker("last", "b")
        cycle("ctrl+shift+Tab", "middle")
        marker("middle", "c")
        ui.key("ctrl+shift+e")
        ui.wait("split terminal", lambda: len(ui.pty_masters()) == 4)
        ui.control(None, "Magnify Current Pane")
        ui.click(930, 350)
        record("right")
        ui.key("alt+m")
        ui.control(None, "Restore Pane Layout")
        # The new split workspace follows both standalone sessions.
        cycle("ctrl+Tab", "first")
        marker("first", "d")
        cycle("ctrl+shift+Tab", "middle")
        marker("right", "e")
        ui.control(None, "Restore Pane Layout")
        ui.key("ctrl+n")
        ui.control("dialog", "Add to workspace")
        ui.key("Escape")
        ui.wait("picker dismissed", lambda: ui.find("dialog", "Add to workspace") is None)
        cycle("ctrl+shift+Tab", "last")
        marker("last", "f")
        cycle("ctrl+shift+j", "middle")
        marker("right", "g")
        before = ui.pty_masters()
        ui.key("ctrl+t")
        ui.wait("new local tab", lambda: len(ui.pty_masters() - before) == 1)
        output = profile / "new-tty"
        ui.type_text("tty > " + quote(str(output)))
        ui.key("Return")
        ui.wait("first command reached new tab", lambda: output.exists() and output.read_text().strip())
        assert ui.pty_masters() - before == {int(output.read_text().strip().split("/")[-1])}
        saved = json.loads(archive.read_text())
        assert [t["tabId"] for t in saved["tabs"]] == ["first", "last", saved["activeTabId"], "middle"]
        cycle("ctrl+Tab", "middle")
        marker("right", "h")
        assert all((profile / (k + "-input")).read_bytes() == v for k, v in inputs.items())
        print("Tab cycling, wrap, zoom, picker dismissal, custom chord and new tab:", inputs)


if __name__ == "__main__":
    run_private(exercise, __doc__)
