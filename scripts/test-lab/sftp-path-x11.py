"""Exercise the SFTP path input in the local pane, remote pane and SSH terminal sidebar."""
import json
import os
from pathlib import Path
import runpy
import sys
import time
from native_x11 import native_window, run_private

fixture = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
VAULT_SEARCH = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."
PATH_ENTRY = "/path/to/directory"


def exercise(binary, profile):
    home = profile / "home"
    home.mkdir()
    os.environ["HOME"] = str(home)
    (home / "visible-lab").mkdir()
    (home / "visible-lab" / "local-child.txt").touch()
    (home / ".secret-lab").mkdir()
    (home / "local-marker.txt").touch()
    for index in range(10):
        (home / f"cap-lab-{index}").mkdir()
    show_hidden = os.environ.get("NETCATTY_SFTP_PATH_HIDDEN") == "1"
    rename_protocol = os.environ.get("NETCATTY_SFTP_RENAME_PROTOCOL")
    force_scp = rename_protocol in ("scp", "scp-legacy")
    auto_fallback = rename_protocol == "auto-fallback"
    trace_scp = force_scp or auto_fallback
    sudo_sftp = rename_protocol == "sudo"
    dedicated = os.environ.get("NETCATTY_SFTP_DEDICATED") == "1"
    reopen_sidebar = os.environ.get("NETCATTY_SFTP_SIDEBAR_REOPEN") == "1"
    with fixture["openssh"](log_sftp=os.environ.get("NETCATTY_SFTP_FILTER") == "1",
                            sftp_subsystem=not auto_fallback) as (server, port, _, password):
        docker = fixture["docker"]
        docker("exec", "-u", "nctclone", server, "sh", "-ec",
               "cd && mkdir visible-lab .secret-lab && touch remote-marker.txt visible-lab/remote-child.txt")
        docker("exec", "-u", "nctclone", server, "mkdir", *[f"/home/nctclone/cap-lab-{i}" for i in range(10)])
        if os.environ.get("NETCATTY_SFTP_RENAME_DESTINATION") == "1":
            (home / "visible-lab" / "left-child.txt").touch()
            docker("exec", "-u", "nctclone", server, "touch",
                   "/home/nctclone/visible-lab/right-child.txt", "/home/nctclone/visible-lab/sidebar-child.txt")
        if os.environ.get("NETCATTY_SFTP_ENTRY_DIALOGS") == "1":
            from sftp_entry_defaults import seed
            seed(docker, server, home)
        docker("exec", server, "touch", "/tmp/remote-tmp-marker.txt")
        host = {"id": "path", "label": "Path host", "protocol": "ssh", "hostname": "127.0.0.1",
                "username": "nctclone", "port": port, "authMethod": "password", "password": password,
                "tags": []}
        if force_scp:
            host["sftpFileProtocol"] = "scp"
        if dedicated:
            host["deviceType"] = "network"
        if sudo_sftp:
            host["sftpSudo"] = True
            docker("exec", "-i", server, "sh", "-eu", input='''
command -v sudo
printf '%s\n' 'nctclone ALL=(root) ALL' > /etc/sudoers.d/netcatty-test
chmod 440 /etc/sudoers.d/netcatty-test
visudo -cf /etc/sudoers.d/netcatty-test
for pane in right sidebar; do
  printf '%s' "root-only bytes for $pane" > "/root/netcatty-privileged-$pane.txt"
  chmod 600 "/root/netcatty-privileged-$pane.txt"
done
''')
        if trace_scp:
            real_python = docker("exec", server, "sh", "-c", "command -v python3")
            run_helper = "exit 70" if rename_protocol == "scp-legacy" else f'exec {real_python} "$@"'
            docker("exec", "-i", server, "sh", "-eu", input=f'''cat > /usr/local/bin/python3 <<'SH'
#!/bin/sh
printf '%s\\n' "$SSH_CONNECTION" >> /tmp/netcatty-scp-rename.log
{run_helper}
SH
chmod 755 /usr/local/bin/python3
''')

        def scp_rename_peers():
            return docker("exec", server, "sh", "-c",
                          "test ! -f /tmp/netcatty-scp-rename.log || cat /tmp/netcatty-scp-rename.log").splitlines()

        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        rebound_filter = os.environ.get("NETCATTY_SFTP_FILTER_REBIND") == "1"
        filter_keys = (
            {"customKeyBindings": {"search-terminal": {"pc": "Ctrl + G"}}, "hotkeyScheme": "pc"}
            if rebound_filter else {}
        )
        from sftp_filter_lifetime import key_conflict
        conflict = key_conflict()
        if conflict:
            filter_keys.update(hotkeyScheme=conflict["scheme"], customKeyBindings=conflict["bindings"])
        (profile / "settings.json").write_text(json.dumps({"settings": {
            **filter_keys,
            "sftpDefaultViewMode":"tree" if os.environ.get("NETCATTY_SFTP_PHYSICAL_DELETE") == "1" else "list", "fileAssociations":[{"extension":"txt","opener":"builtin-editor"}], "sftpShowHiddenFiles": show_hidden, "terminalSettings": {"verifyHostKeys": False}}}))
        with native_window(binary) as ui:
            text = lambda n: ui.atspi.Text.get_text(n, 0, -1)
            bounds = lambda n: n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def item(name, part, role=None):
                def find():
                    for n in ui.elements():
                        if n.get_name() != name or (role and n.get_role_name() != role):
                            continue
                        r = bounds(n)
                        if r.width > 0 and (part == "sidebar" or (r.x < 640) == (part == "left")):
                            return n
                return ui.wait(f"{part} {name}", find)

            def click(n):
                r = bounds(n)
                ui.click(r.x + r.width // 2, r.y + r.height // 2)

            def start(part):
                button = item("Edit path", part, "button")
                r = bounds(button)
                if part == "right":
                    # The remaining space before the pencil belongs to the breadcrumb.
                    ui.xdo("mousemove", "--window", ui.window, r.x - 24, r.y + r.height // 2,
                           "click", "--repeat", 2, 1)
                else:
                    click(button)
                return ui.control("entry", PATH_ENTRY)

            def verify_failed_navigation(part, cwd, child):
                marker = "local-marker.txt" if part=="left" else "remote-marker.txt"
                def check(tag):
                    time.sleep(.55)
                    e=start(part); actual=text(e); ui.key("Escape")
                    ui.wait("exit path", lambda: not ui.find("entry",PATH_ENTRY))
                    proof=item(marker,part)
                    print(part,tag,actual,proof.get_name(),flush=True);assert actual==cwd
                def submit(value):
                    e=start(part);ui.type_text(value);ui.wait("typed path",lambda:text(e)==value);ui.key("Return")
                    ui.wait("submitted",lambda:not ui.find("entry",PATH_ENTRY))
                item(marker,part)
                submit(cwd+"/missing-dir");check("missing directory rollback")
                if part=="left":
                    (home/"visible-lab").chmod(0)
                else:
                    docker("exec",server,"chmod","000",cwd+"/visible-lab")
                try:
                    entry=start(part);ui.type_text("visible-lab")
                    click(item(cwd+"/visible-lab",part,"button"))
                    check("denied candidate rollback")
                    r=bounds(item("visible-lab",part))
                    ui.xdo("mousemove","--window",ui.window,r.x+28,r.y+r.height//2,"click","--repeat",2,1)
                    check("denied folder double-click rollback")
                finally:
                    if part=="left":(home/"visible-lab").chmod(0o755)
                    else:docker("exec",server,"chmod","755",cwd+"/visible-lab")
                submit(cwd+"/visible-lab");item(child,part)
                print(part,"retry succeeded on the original directory",flush=True)
            def verify(part, cwd, child):
                if sudo_sftp:
                    if part == "left":
                        return
                    original, renamed = (f"netcatty-privileged-{part}{suffix}.txt" for suffix in ("", "-renamed"))
                    first_file = ui.wait(f"{part} elevated browser finished listing", lambda:
                        ui.find(None, original) or ui.find(None, "remote-marker.txt"))
                    if first_file.get_name() != original:
                        path_input = start(part)
                        ui.wait("focused elevated path input", lambda:
                            path_input.get_state_set().contains(ui.atspi.StateType.FOCUSED))
                        ui.key("ctrl+a")
                        ui.type_text("/root")
                        ui.wait("typed root-only directory", lambda: text(path_input) == "/root")
                        ui.key("Return")
                    click(item(original, part))
                    ui.key("ctrl+c")
                    entry = ui.control("entry", original)
                    ui.key("ctrl+a")
                    ui.type_text(renamed)
                    ui.wait("typed new root-only filename", lambda: text(entry) == renamed)
                    ui.key("Return")
                    item(renamed, part)
                    assert docker("exec", server, "cat", f"/root/{renamed}") == f"root-only bytes for {part}"
                    docker("exec", "-u", "nctclone", server, "test", "!", "-r", f"/root/{renamed}")
                    print(part, "password-authenticated sudo session renamed a real root-only file", flush=True)
                    return
                if os.environ.get("NETCATTY_SFTP_FILTER") == "1":
                    from sftp_filter_lifetime import verify as verify_filter
                    verify_filter(ui, part, cwd, child, server, docker, item, start, bounds)
                    return
                if os.environ.get("NETCATTY_SFTP_PATH_PHYSICAL") == "1":
                    from sftp_physical_paths import verify as verify_physical_paths
                    verify_physical_paths(ui, part, cwd, server, docker, item, start, bounds)
                    return
                if os.environ.get("NETCATTY_SFTP_PATH_ROLLBACK") == "1":
                    verify_failed_navigation(part, cwd, child)
                    return
                marker = "local-marker.txt" if part == "left" else "remote-marker.txt"
                item(marker, part)
                entry = start(part)
                print("opened", part, repr(text(entry)), ui.atspi.Text.get_n_selections(entry), flush=True)
                assert text(entry) == cwd, (part, text(entry), cwd)
                ui.wait("select all on open", lambda: ui.atspi.Text.get_n_selections(entry) == 1)
                marker_after = "listed-after-refresh-" + part
                if part == "left":
                    (home / marker_after).touch()
                else:
                    docker("exec", server, "touch", "/home/nctclone/" + marker_after)
                ui.key("Return")
                ui.wait("unchanged path closed", lambda: not ui.find("entry", PATH_ENTRY))
                time.sleep(.2)
                assert ui.find(None, marker_after) is None, "unchanged directory unexpectedly refreshed"
                entry = start(part)
                ui.type_text("cap-lab")
                def cap():
                    return [n for n in ui.elements() if n.get_role_name() == "button"
                            and (n.get_name() or "").startswith(cwd + "/cap-lab-")]
                ui.wait("at most eight matching suggestions", lambda: len(cap()) == 8)
                ui.key("Down")
                def highlighted():
                    return next((n.get_name() for n in cap() if n.get_state_set().contains(ui.atspi.StateType.SELECTED)), None)
                first = ui.wait("first suggestion", highlighted)
                ui.key("Up")
                ui.wait("up wrapped to another suggestion", lambda: highlighted() not in (None,first))
                ui.key("Down")
                ui.wait("down wrapped back to first suggestion", lambda: highlighted() == first)
                ui.key("ctrl+a")
                ui.type_text("ViS")
                ui.wait("typing replaced the current path", lambda: text(entry) == "ViS")
                folder = cwd + "/visible-lab"
                item(folder, part, "button")
                print("candidate", part, folder, flush=True)
                ui.key("Down")
                ui.wait("highlighted folder", lambda: item(folder, part, "button").get_state_set()
                        .contains(ui.atspi.StateType.SELECTED))
                ui.key("Tab")
                ui.wait("Tab completed the highlighted folder", lambda: text(ui.control("entry", PATH_ENTRY)) == folder)
                ui.key("Return")
                item(child, part)
                entry = start(part)
                ui.type_text("/tm")
                item("/tmp", part, "button")
                ui.key("Escape")
                item(child, part)
                entry = start(part)
                ui.type_text("/tm")
                ui.wait("new query", lambda: text(entry) == "/tm")
                if part == "right":
                    click(item("/tmp", part, "button"))
                else:
                    ui.key("Up"); ui.key("Return")
                if part != "left":
                    item("remote-tmp-marker.txt", part)
                entry = start(part)
                assert text(entry) == "/tmp", (part, text(entry))
                ui.type_text("  " + cwd + "  ")
                ui.wait("typed path before submission", lambda: text(entry) == "  " + cwd + "  ")
                ui.key("Return" if part == "right" else "Tab")
                item(marker, part)
                entry = start(part)
                ui.type_text("secret-lab")
                ui.wait("hidden query", lambda: text(entry) == "secret-lab")
                option = cwd + "/.secret-lab"
                if show_hidden:
                    item(option, part, "button")
                else:
                    assert ui.find("button", option) is None
                ui.key("Escape")
                item(marker, part)
                item(marker_after, part)
                print(part, "8-folder cap, arrows wrap, unchanged path stays cached, hidden setting", show_hidden,
                      "selected all, completed Tab, opened quick path,"
                      " cancelled, and reopened trimmed path", flush=True)
            ui.control("entry", VAULT_SEARCH)
            ui.open_menu(440, 220, "Open SFTP")
            ui.click_control("menu item", "Open SFTP")
            if os.environ.get("NETCATTY_SFTP_DUAL_DRAG_PASTE") == "1":
                from sftp_modal_keys import verify_dual_pane_drag_and_paste
                verify_dual_pane_drag_and_paste(ui, item, bounds, home, profile, docker, server)
                return
            verify("right", "/home/nctclone", "remote-child.txt")
            if trace_scp:
                pane_scp_calls = len(scp_rename_peers())
                assert pane_scp_calls >= 6, pane_scp_calls
            verify("left", str(home), "local-child.txt")
            ui.click(16, 22)
            ui.control("entry", VAULT_SEARCH)
            if conflict:
                ui.open_menu(440, 220, "Open SFTP")
                ui.click_control("menu item", "Connect")
            else:
                ui.key("ctrl+j")
                ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(host["label"])
                time.sleep(.3); ui.key("Return")
            ui.control("toggle button", "Compose Bar")
            ui.wait("real SSH terminal connected", lambda: "Starting session: shell" in
                    docker("exec", server, "cat", "/tmp/remote-copy-sshd.log"))

            def terminal_identity(stage):
                proof = f"/tmp/netcatty-protocol-shell-{stage}"
                ui.click(330, 380)
                ui.type_text(f"printf '%s\\n' \"$$\" \"$SSH_CONNECTION\" > {proof}")
                ui.key("Return")
                return ui.wait("original SSH shell wrote " + stage, lambda:
                    docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", proof))

            if reopen_sidebar or dedicated:
                original_shell = terminal_identity("before")
            ui.click_control("button", "Open SFTP")
            verify("sidebar", "/home/nctclone", "remote-child.txt")
            if reopen_sidebar:
                before = len(scp_rename_peers()) if trace_scp else 0
                child = "sidebar-child-renamed.txt"
                directory = "/home/nctclone/visible-lab"
                input_node = start("sidebar")
                ui.key("ctrl+a")
                ui.type_text(directory)
                ui.wait("typed a non-home sidebar directory", lambda: text(input_node) == directory)
                ui.key("Return")
                item(child, "sidebar")
                ui.click_control("button", "Close panel")
                ui.wait("file sidebar closed", lambda: not ui.find(None, child))
                ui.click_control("button", "Open SFTP")
                click(item(child, "sidebar"))
                ui.key("ctrl+c")
                ui.control("dialog", "Rename")
                entry = ui.control("entry", child)
                ui.key("ctrl+a")
                ui.type_text("sidebar-reopened.txt")
                ui.wait("typed renamed file after reopen", lambda: text(entry) == "sidebar-reopened.txt")
                ui.key("Return")
                item("sidebar-reopened.txt", "sidebar")
                nested = docker("exec", server, "cat", directory + "/sidebar-reopened.txt")
                assert nested == "sidebar-tree-source", nested
                if trace_scp:
                    assert len(scp_rename_peers()) == before + 1
                assert terminal_identity("after") == original_shell
                print("The reopened sidebar kept the nested directory, file protocol, source bytes and SSH shell.", flush=True)
            if not conflict and os.environ.get("NETCATTY_SFTP_FILTER") == "1":
                ui.click(300, 325)
                ui.key("ctrl+g" if rebound_filter else "ctrl+f")
                ui.control("entry", "Search...")
                assert not ui.find("entry", "Filter by filename...")
                assert not ui.find("entry", "Filter files...")
                ui.key("Escape")
                ui.wait("terminal search dismissed", lambda: not ui.find("entry", "Search..."))
                print("Focused SSH canvas opened terminal search while its file sidebar remained visible.", flush=True)
            sessions = docker("exec", server, "cat", "/tmp/remote-copy-sshd.log")
            sftp_sessions = sum("subsystem 'sftp'" in line for line in sessions.splitlines())
            if trace_scp:
                sidebar_peers = scp_rename_peers()[pane_scp_calls:]
                sidebar_scp_calls = len(sidebar_peers)
                assert sftp_sessions == 0 and sidebar_scp_calls >= 6, (sftp_sessions, sidebar_scp_calls)
                if reopen_sidebar or dedicated:
                    assert (original_shell.splitlines()[-1] in sidebar_peers) != dedicated
                print(f"Both entrances used {rename_protocol} over SSH exec. The dual pane and terminal sidebar "
                      f"invoked the rename helper {pane_scp_calls} and {sidebar_scp_calls} times.", flush=True)
            elif sudo_sftp:
                assert sftp_sessions == 0 and "Starting session: command" in sessions
                print("Both entrances used elevated SFTP over SSH exec.", flush=True)
            else:
                assert sftp_sessions in ((2, 3) if reopen_sidebar else (2,)), sftp_sessions
                print("Remote pane and terminal sidebar each used an actual SFTP subsystem.", flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--filter-reference"]:
        from sftp_filter_lifetime import release
        release(*sys.argv[2:])
    else:
        run_private(exercise, __doc__)
