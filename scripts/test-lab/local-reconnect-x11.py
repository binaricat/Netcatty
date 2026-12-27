#!/usr/bin/env python3
"""Exercise saved local startup commands on real Linux PTYs across reconnect and clone operations.

Usage: python3 scripts/test-lab/local-reconnect-x11.py target/debug/netcatty-gpui
Dependencies: see workspace-add-x11.py, plus xlsatoms and libxcb.
"""
import json
import os
from pathlib import Path
import shlex
import subprocess
import time

from native_x11 import native_window, run_private


SHELL = "/bin/bash"
ARGS = ["--noprofile", "--norc"]


def open_saved(ui):
    ui.control("frame", "Vaults")
    ui.key("ctrl+j")
    search = ui.control("entry", "Search hosts or tabs")
    ui.type_text("Snapshot host")
    ui.wait("filtered host", lambda: ui.atspi.Text.get_text(search, 0, -1) == "Snapshot host")
    ui.key("Return")
    ui.wait("initial PTY", lambda: len(ui.pty_masters()) == 1)


def tab_action(ui, action):
    ui.open_menu(153, 22, action)
    ui.click_control("menu item", action)


def shell_input(ui, text, x=640):
    ui.click(x, 410)
    ui.type_text(text)
    ui.key("Return")


def edit_saved_field(ui, name, value, vault, key):
    tab_action(ui, "Edit host")
    role = "entry" if name == "Start directory" else None
    ui.click_control(role, name)
    ui.key("ctrl+a")
    subprocess.run(["xclip", "-selection", "clipboard", "-in"], input=value, text=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
    ui.key("ctrl+v")
    ui.wait("edited host field", lambda: ui.atspi.Text.get_text(ui.control(role, name), 0, -1) == value)
    ui.click_control("button", "Save")
    ui.wait("updated saved host", lambda: json.loads(vault.read_text())["payload"]["hosts"][0][key] == value)
    ui.wait("host form closed", lambda: ui.find("entry", "e.g. Project A · CMD") is None)


def focus_popup(ui):
    original = ui.window
    def popup():
        visible = ui.xdo("search", "--all", "--onlyvisible", "--pid", ui.process.pid, "--name", ".*").splitlines()
        others = [win for win in visible if win != original]
        return others[0] if len(others) == 1 else None
    ui.window = ui.wait("separate terminal window", popup)
    ui.xdo("windowfocus", "--sync", ui.window)
    assert ui.xdo("getwindowpid", ui.window) == str(ui.process.pid)
    print("Standalone terminal window", ui.window, "main window", original, flush=True)
    return original


def close_popup(ui, main, popup_pid, original_ttys):
    ui.request_close()
    ui.wait("popup released its own terminal", lambda: not Path(f"/proc/{popup_pid}").exists()
            and ui.pty_masters() == original_ttys)
    ui.wait("main window remains", lambda: ui.find_window() == main)
    ui.window = main
    ui.xdo("windowfocus", "--sync", main)


def probe(ui, result, expected_cwd, token, counter, expected_records, x=640):
    if token != "absent":
        ui.wait("startup reached the new shell",
                lambda: counter.is_file() and len(counter.read_text().splitlines()) >= len(expected_records))
    shell_input(ui, "{ echo $$; tty; pwd -P; printenv NETCATTY_LOCAL_STARTUP || echo absent; } > "
                + shlex.quote(str(result)), x)
    ui.wait("new shell wrote its identity", lambda: result.is_file() and len(result.read_text().splitlines()) == 4)
    pid, tty, cwd, startup = result.read_text().splitlines()
    process = Path("/proc") / pid
    executable = (process / "exe").resolve(strict=True)
    argv = (process / "cmdline").read_bytes().decode().rstrip("\x00").split("\x00")
    records = counter.read_text().splitlines()
    print(f"{result.name}: pid={pid} {tty} {argv!r} cwd={cwd} startup={startup} total startup writes={len(records)}", flush=True)
    assert executable == Path(SHELL).resolve() and argv[1:] == ARGS, (executable, argv)
    assert tty.startswith("/dev/pts/") and int(Path(tty).name) in ui.pty_masters(), tty
    assert Path(cwd).resolve() == expected_cwd.resolve(), (cwd, expected_cwd)
    assert startup == token and records == expected_records, (startup, token, records, expected_records)
    return int(pid), int(Path(tty).name)


def startup(token, counter):
    return f"export NETCATTY_LOCAL_STARTUP={token}; echo {token} >> " + shlex.quote(str(counter))


def exercise(binary, profile):
    first, second = profile / "first", profile / "second"
    first.mkdir()
    second.mkdir()
    counter = profile / "startups"
    restore = profile / "session-restore.json"
    settings = {"settings": {"terminalSettings": {"startupCommandDelayMs": 0, "sshAutoReconnectEnabled": True,
                                                 "sshAutoReconnectInterval": 1}}}
    (profile / "settings.json").write_text(json.dumps(settings))
    host = {"id": "snapshot-host", "label": "Snapshot host", "hostname": "localhost",
            "username": "", "tags": [], "os": "linux", "protocol": "local",
            "localShell": SHELL, "localShellArgs": ARGS, "localStartDir": str(first),
            "startupCommand": startup("initial", counter)}

    def write_vault(hosts):
        payload = {"hosts": hosts, "keys": [], "snippets": [], "syncedAt": 0}
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": payload}))

    write_vault([host])
    with native_window(binary) as ui:
        open_saved(ui)
        initial_pid, _ = probe(ui, profile / "saved", first, "initial", counter, ["initial"])

        def saved_pane():
            if restore.is_file():
                state = json.loads(restore.read_text())
                for workspace in state.get("workspaces", {}).values():
                    for pane in workspace["panes"].values():
                        if pane.get("hostId") == host["id"] and pane.get("localStartDir") == str(first):
                            return pane

        pane = ui.wait("persisted local session snapshot", saved_pane)
        assert pane["localShell"] == SHELL and pane["localShellArgs"] == ARGS and "startupCommand" not in pane, pane
        baseline = restore.read_bytes()
        shell_input(ui, "exit 27")
        ui.wait("local shell exited", lambda: not Path(f"/proc/{initial_pid}").exists())
        time.sleep(1.5)  # Past the configured SSH retry interval; a local shell stays closed.
        children = subprocess.check_output(["ps", "-eo", "ppid=,comm="], text=True).splitlines()
        assert [str(ui.process.pid), "bash"] not in [line.split() for line in children]
        assert counter.read_text().splitlines() == ["initial"]
        tab_action(ui, "Reconnect")
        manual_pid, _ = probe(ui, profile / "manual", first, "initial", counter, ["initial"] * 2)
        assert manual_pid != initial_pid
        startup_field = "Command to run after shell starts (e.g. npm run dev)"
        vault = profile / "vault.json"
        edit_saved_field(ui, startup_field, startup("edited", counter), vault, "startupCommand")
        tab_action(ui, "Reconnect")
        changed_pid, _ = probe(ui, profile / "manual-edited", first, "edited", counter, ["initial"] * 2 + ["edited"])
        assert changed_pid != manual_pid
        edit_saved_field(ui, "Start directory", str(second), vault, "localStartDir")
        tab_action(ui, "Reconnect")
        suppressed_pid, _ = probe(ui, profile / "manual-stale", first, "absent", counter, ["initial"] * 2 + ["edited"])
        assert suppressed_pid != changed_pid
        # Detached copies overlay the source snapshot without adopting the newly edited Vault directory.
        existing = ui.pty_masters()
        tab_action(ui, "Copy Tab to New Window")
        main = focus_popup(ui)
        new_ttys = ui.wait("standalone copy created its own PTY", lambda: ui.pty_masters() - existing)
        popup_pid, popup_tty = probe(ui, profile / "standalone-stale", first, "absent",
                                     counter, ["initial"] * 2 + ["edited"])
        assert popup_pid != suppressed_pid and popup_tty in new_ttys
        main_state = json.loads(restore.read_text())
        assert main_state["activeTabId"] == json.loads(baseline)["activeTabId"]
        assert [tab["tabId"] for tab in main_state["tabs"]] == [main_state["activeTabId"]]
        close_popup(ui, main, popup_pid, existing)
        original_pid, original_tty = probe(ui, profile / "main-after-popup-close", first, "absent",
                                          counter, ["initial"] * 2 + ["edited"])
        assert original_pid == suppressed_pid and original_tty in existing

    cases = [
        ("same-target", {}, "current"),
        ("legacy-snapshot", {}, "current"),
        ("ordered-args", {"localShellArgs": list(reversed(ARGS))}, "absent"),
        ("changed-directory", {"localStartDir": str(second)}, "absent"),
        ("changed-shell", {"localShell": "/bin/sh", "localShellArgs": []}, "absent"),
        ("changed-protocol", {"protocol": "ssh"}, "absent"),
        ("removed-host", None, "absent"),
    ]
    for name, changes, token in cases:
        if name == "legacy-snapshot":
            state = json.loads(baseline)
            for tab in state["tabs"]:
                tab.pop("launchTarget", None)
            for workspace in state["workspaces"].values():
                for pane in workspace["panes"].values():
                    pane.pop("launchTarget", None)
            restore.write_text(json.dumps(state))
        else:
            restore.write_bytes(baseline)
        write_vault([] if changes is None else [{**host, "startupCommand": startup("current", counter), **changes}])
        previous = counter.read_text().splitlines()
        with native_window(binary) as ui:
            ui.control("frame", "Snapshot host")
            ui.control("toggle button", "Compose Bar")
            ui.wait("active restored local session automatically opened one PTY", lambda: len(ui.pty_masters()) == 1)
            probe(ui, profile / name, first, token, counter, previous + ([] if token == "absent" else [token]))

    # The directory remembered at shutdown is a one-time restore action. It does
    # not redefine the saved host target, and runs before the first startup command.
    state = json.loads(baseline)
    for name, enabled, saved_path, expected_cwd in [
        ("disabled", False, str(second), first),
        ("absolute", True, str(second), second),
        ("home", True, "~", Path.home()),
        ("home-relative", True, "~/" + os.path.relpath(second, Path.home()), second),
    ]:
        for workspace in state["workspaces"].values():
            for pane in workspace["panes"].values():
                pane["lastCwd"] = saved_path
        restore.write_text(json.dumps(state))
        settings["settings"]["systemPrefs"] = {"restoreTerminalCwd": enabled}
        (profile / "settings.json").write_text(json.dumps(settings))
        write_vault([{**host, "startupCommand": 'export NETCATTY_LOCAL_STARTUP="$PWD"; echo cwd >> ' + shlex.quote(str(counter))}])
        previous = counter.read_text().splitlines()
        with native_window(binary) as ui:
            ui.control("frame", "Snapshot host")
            ui.control("toggle button", "Compose Bar")
            ui.wait("active restored local PTY", lambda: len(ui.pty_masters()) == 1)
            probe(ui, profile / f"restore-cwd-{name}", expected_cwd, str(expected_cwd), counter, previous + ["cwd"])
            if enabled:
                tab_action(ui, "Reconnect")
                probe(ui, profile / f"ordinary-after-restore-{name}", first, str(first), counter, previous + ["cwd"] * 2)

    settings["settings"]["systemPrefs"] = {"restoreTerminalCwd": False}
    (profile / "settings.json").write_text(json.dumps(settings))
    write_vault([host])
    for action in ("Split", "Copy Tab", "Duplicate Session", "Copy Tab to New Window"):
        for moved in (False, True):
            restore.unlink(missing_ok=True)
            before = counter.read_text().splitlines()
            label = action.lower().replace(" ", "-") + ("-after-cd" if moved else "-same-dir")
            with native_window(binary) as ui:
                open_saved(ui)
                source_pid, _ = probe(ui, profile / (label + "-parent"), first, "initial", counter, before + ["initial"])
                if moved:
                    changed = profile / (label + "-cwd")
                    shell_input(ui, "cd " + shlex.quote(str(second)) +
                                r""" && printf '\033]7;file://localhost%s\007' "$PWD" && pwd -P > """ + shlex.quote(str(changed)))
                    ui.wait("changed parent working directory", lambda: changed.is_file() and changed.read_text().strip() == str(second))
                    assert Path(f"/proc/{source_pid}/cwd").resolve() == second.resolve()
                existing = ui.pty_masters()
                if action == "Split":
                    ui.key("ctrl+shift+d")
                else:
                    tab_action(ui, action)
                new_window = action == "Copy Tab to New Window"
                if new_window:
                    main = focus_popup(ui)
                inherited_change = moved and not new_window
                new_ttys = ui.wait("second local PTY", lambda: ui.pty_masters() - existing)
                clone_pid, clone_tty = probe(ui, profile / label, second if inherited_change else first,
                    "absent" if inherited_change else "initial", counter, before + ["initial"] * (1 if inherited_change else 2),
                    x=960 if action == "Split" else 640)
                assert clone_tty in new_ttys and clone_pid != source_pid and Path(f"/proc/{source_pid}").exists()
                if new_window:
                    close_popup(ui, main, clone_pid, existing)
                    assert Path(f"/proc/{source_pid}").exists()


if __name__ == "__main__":
    run_private(exercise, __doc__)
