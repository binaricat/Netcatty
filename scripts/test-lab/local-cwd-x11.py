#!/usr/bin/env python3
"""Check actual Linux PTY working directories after opening, restoring and splitting a saved host.

Requires the same X11 and accessibility dependencies as workspace-add-x11.py.
Usage: python3 scripts/test-lab/local-cwd-x11.py target/debug/netcatty-gpui
"""
import json
import os
from pathlib import Path
import shlex

from native_x11 import native_window, run_private


def saved_connection(ui):
    ui.control("frame", "Vaults")
    ui.key("ctrl+j")
    search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
    ui.type_text("Cwd fixture")
    ui.wait("host search", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Cwd fixture")
    ui.key("Return")
    ui.wait("one new PTY", lambda: len(ui.pty_masters()) == 1)


def report(ui, result, expected, *, x=640, startup_count, startup=True):
    if startup:
        ready = result.parent / "startup-count"
        ui.wait("host startup command completed",
                lambda: ready.is_file() and len(ready.read_text().splitlines()) >= startup_count)
    ui.click(x, 410)
    ui.type_text("{ tty; pwd -P; printenv HOME TERM COLORTERM; printenv NETCATTY_GROUP_PROBE || echo absent; "
                 "printenv NETCATTY_STARTUP_SENTINEL || echo absent; } > " + shlex.quote(str(result)))
    ui.key("Return")
    ui.wait("live PTY working directory and environment",
            lambda: result.is_file() and len(result.read_text().splitlines()) == 7)
    tty, cwd, child_home, term, colorterm, group_env, startup_env = result.read_text().splitlines()
    print(f"{result.name}: {tty}, cwd={cwd}, shell home={child_home}, "
          f"TERM={term}, COLORTERM={colorterm}, group variable={group_env}, startup variable={startup_env}", flush=True)
    assert tty.startswith("/dev/pts/"), tty
    assert Path(cwd).resolve() == expected.resolve(), (result.name, cwd, expected)
    assert Path(child_home).resolve() == Path.home().resolve(), (result.name, child_home)
    assert (term, colorterm) == ("xterm-256color", "truecolor"), (term, colorterm)
    assert group_env == "from-parent", (result.name, group_env)
    assert startup_env == ("explicit" if startup else "absent"), (result.name, startup_env)
    assert len((result.parent / "startup-count").read_text().splitlines()) == startup_count
    return int(Path(tty).name)


def choose_saved(ui, shortcut):
    before = ui.pty_masters()
    ui.key(shortcut)
    search = ui.control("entry", "Search hosts, tags, or local shells...")
    ui.type_text("Cwd fixture")
    ui.wait("filtered picker", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Cwd fixture")
    ui.key("Return")
    ui.click_control("button", "Add 1")
    return ui.wait("newly selected session", lambda: ui.pty_masters() - before)


def exercise(binary, profile):
    os.environ["NETCATTY_GROUP_PROBE"] = "from-parent"
    app_home = Path.home()
    shell_home = profile / "shell-home"
    shell_home.mkdir()
    counter = profile / "startup-count"
    def startups():
        return len(counter.read_text().splitlines()) if counter.is_file() else 0

    command = "export NETCATTY_STARTUP_SENTINEL=explicit; echo ready >> " + shlex.quote(str(counter))
    (profile / "settings.json").write_text(json.dumps({"settings":{"terminalSettings":{"startupCommandDelayMs":0, "terminalEmulationType":"xterm"}}}))
    directory = profile / "work"
    directory.mkdir()
    (profile / "vault.json").write_text(json.dumps({"schemaVersion":1, "payload":{
        "hosts":[{"id":"cwd-host","label":"Cwd fixture","hostname":"localhost","username":"",
                  "tags":[], "os":"linux","group":"Lab","protocol":"local",
                  "localShell":"/bin/sh","localStartDir":str(directory),
                  "startupCommand":command}],
        "groupConfigs":[{"path":"Lab","environmentVariables":[{"name":"HOME","value":str(shell_home)},
            {"name":"NETCATTY_GROUP_PROBE","value":"from-group"},
            {"name":"TERM","value":"group-term"},{"name":"COLORTERM","value":"group-color"}]}],
        "customGroups":["Lab"],"keys":[],"snippets":[],"syncedAt":0}}))
    restore = profile / "session-restore.json"
    with native_window(binary) as ui:
        saved_connection(ui)
        report(ui, profile / "valid", directory, startup_count=1)
        ui.wait("saved launch directory", lambda: restore.is_file() and str(directory) in restore.read_text())

    # The saved pathname now exists as a regular file rather than the original directory.
    directory.rmdir()
    directory.write_text("regular file")
    with native_window(binary) as ui:
        ui.wait("active local shell restored automatically", lambda: len(ui.pty_masters()) == 1)
        report(ui, profile / "auto-restored-file", app_home, startup_count=2)
        ui.open_menu(153, 22, "Reconnect")
        ui.click_control("menu item", "Reconnect")
        ui.wait("restored connection", lambda: len(ui.pty_masters()) == 1)
        report(ui, profile / "restored-file", app_home, startup_count=3)

    # Start with Vault selected and no restored sessions for an independent saved-host launch.
    restore.unlink()
    directory.unlink()
    with native_window(binary) as ui:
        expected_count = startups() + 1
        saved_connection(ui)
        report(ui, profile / "missing", app_home, startup_count=expected_count)
        ui.type_text(r"""printf '\033]7;file://localhost%s\007' "$PWD" """)
        ui.key("Return")
        before = ui.pty_masters()
        ui.key("ctrl+shift+d")
        ui.wait("split opened a new PTY", lambda: len(ui.pty_masters() - before) == 1)
        assert report(ui, profile / "split", app_home, x=960, startup_count=expected_count, startup=False) in ui.pty_masters() - before
        appended = choose_saved(ui, "ctrl+n")
        assert report(ui, profile / "appended", app_home, x=1100, startup_count=expected_count + 1) in appended
        created = choose_saved(ui, "ctrl+shift+j")
        assert report(ui, profile / "created", app_home, startup_count=expected_count + 2) in created


if __name__ == "__main__":
    run_private(exercise, __doc__)
