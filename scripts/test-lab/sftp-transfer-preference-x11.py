"""Use both GPUI SFTP panes to transfer files by preference against a real OpenSSH service."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

from native_x11 import native_window, run_private

fixture = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
openssh, docker = fixture["openssh"], fixture["docker"]


def exercise(binary, profile):
    scenario = os.environ.get("NETCATTY_SFTP_RECOVERY")
    with openssh(log_sftp=scenario == "transfer-retry") as (container, port, _, password):
        # The default local pane starts at HOME. Isolate both sides from personal files.
        home = profile / "home"
        home.mkdir()
        os.environ["HOME"] = str(home)
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(profile)
        local = {"local-list-up.txt": "local list content\n",
                 "local-folder/local-tree-up.txt": "local nested content\n"}
        remote = {"remote-list-down.txt": "remote list content\n",
                  "menu-down.txt": "menu content\n",
                  "remote-folder/remote-tree-down.txt": "remote nested content\n"}
        if scenario == "transfer-paths":
            remote["remote-folder/目录/a\\b:1. "] = "nested POSIX name\n"
            remote["report:today. "] = "selected POSIX name\n"
            remote["clipboard:copy.txt"] = "clipboard route\n"
            remote["dragged.txt "] = "drag route\n"
        if scenario == "os-file-clipboard":
            local["part #一.bin"] = "X11 clipboard file\u0000\n"
            local["input folder/nested file.bin"] = "X11 nested file\u0000\n"
        if scenario == "transfer-batch":
            from sftp_conflict_batch_keys import seed
            seed(local, remote)
        if scenario == "transfer-retry":
            local["retry-file.txt"] = "retry source bytes\n"
            docker("exec", container, "mkdir", "-m", "755", "/home/nctclone/retry-target")
            docker("exec", container, "sed", "-i", "s/-l VERBOSE/-l DEBUG3/", "/usr/local/bin/log-sftp")
        if scenario == "same-host":
            remote["remote-folder/dir-payload/proof.txt"] = "remote directory payload\n"
        for rel, content in local.items():
            file = home / rel
            file.parent.mkdir(exist_ok=True)
            file.write_text(content)
        for rel, content in remote.items():
            docker("exec", "-i", "-u", "nctclone", container, "sh", "-eu", "-c",
                   'cd /home/nctclone; mkdir -p "$(dirname "$1")"; cat > "$1"',
                   "sh", rel, input=content)
        if scenario == "transfer-paths":
            docker("exec", "-u", "nctclone", container, "ln", "-s", "remote-tree-down.txt",
                   "/home/nctclone/remote-folder/readme-link")
        host = {"id":"transfer-ssh", "label":"Transfer source", "protocol":"ssh",
                "hostname":"127.0.0.1", "port":port, "username":"nctclone",
                "authMethod":"password", "password":password,"tags":[]}
        retry_scp = scenario == "transfer-retry" and os.environ.get("NETCATTY_SFTP_RETRY_PROTOCOL") == "scp"
        if retry_scp:
            host["sftpFileProtocol"] = "scp"
            # Observe the real SCP shell publication. Forward both paths verbatim to link(1).
            recorder = '#!/bin/sh\nprintf "%s\\n" "$2" >> /tmp/retry-link-command\nexec /usr/bin/link "$@"\n'
            docker("exec", "-i", container, "sh", "-ec",
                   "cat > /usr/local/bin/link && chmod 755 /usr/local/bin/link", input=recorder)
        (profile / "vault.json").write_text(json.dumps({
            "schemaVersion":1, "payload":{"hosts":[host],"keys":[],"snippets":[],"syncedAt":0}
        }))
        (profile / "settings.json").write_text(json.dumps({"settings":{
            "sftpDoubleClickBehavior":os.environ.get("NETCATTY_SFTP_DOUBLE_CLICK", "transfer"), "sftpTreeDoubleClickBehavior":"expand",
            "terminalSettings":{"verifyHostKeys":False}
        }}))
        with native_window(binary) as ui:
            ui.control("frame","Vaults")
            ui.open_menu(440,220,"Open SFTP")
            ui.click_control("menu item","Open SFTP")

            def locate(name, role, left):
                midpoint = 640
                def get():
                    for node in ui.elements():
                        if node.get_role_name()!=role or node.get_name()!=name:
                            continue
                        rect=node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                        if rect.width and (rect.x+rect.width//2 < midpoint)==left:
                            return rect
                    return None
                return ui.wait(("left " if left else "right ")+role+" "+name,get)

            def click_row(name, role, left, menu=False):
                box=locate(name,role,left)
                x,y=box.x+min(100,box.width//2),box.y+box.height//2
                if menu:
                    ui.open_menu(x,y,"Open")
                    ui.click_control("menu item","Open")
                else:
                    ui.xdo("mousemove","--window",ui.window,x,y,"click","--repeat",2,1)

            def transferred(rel, left):
                name=Path(rel).name
                source=(local if left else remote)[rel]
                digest=hashlib.sha256(source.encode()).hexdigest()
                def saved():
                    if left:
                        data=docker("exec",container,"sh","-c",
                                    'test ! -f "$1" || sha256sum "$1"',
                                    "sh",f"/home/nctclone/{name}")
                        return data.split()[:1]==[digest]
                    file=home/name
                    return file.exists() and hashlib.sha256(file.read_bytes()).hexdigest()==digest
                ui.wait("transferred exact bytes "+rel,saved)
                assert ui.find("button","Find") is None
                print("Uploaded" if left else "Downloaded",rel,digest,flush=True)

            if scenario == "transfer-batch":
                from sftp_conflict_batch_keys import verify
                return verify(ui, locate, click_row, docker, container)
            if scenario == "transfer-paths":
                click_row("report:today. ", "list item", False)
                transferred("report:today. ", False)

                folder = locate("remote-folder", "list item", False)
                ui.open_menu(folder.x + 70, folder.y + folder.height // 2, "Download to Other Pane")
                ui.click_control("menu item", "Download to Other Pane")
                output = home / "remote-folder"
                expected = {"remote-tree-down.txt": remote["remote-folder/remote-tree-down.txt"],
                            "readme-link": remote["remote-folder/remote-tree-down.txt"],
                            "目录/a\\b:1. ": remote["remote-folder/目录/a\\b:1. "]}
                ui.wait("recursive transfer preserving names and source link bytes", lambda: all(
                    (output / name).is_file() and (output / name).read_text() == data
                    for name, data in expected.items()))
                assert sorted(str(f.relative_to(output)) for f in output.rglob("*") if f.is_file()) == sorted(expected)
                print("Downloaded three files with exact names and contents, including a source file link.", flush=True)

                def point(name, left):
                    row = locate(name, "list item", left)
                    return row.x + 65, row.y + row.height // 2

                ui.click(*point("clipboard:copy.txt", False))
                ui.key("ctrl+c")
                ui.click(*point("local-list-up.txt", True))
                ui.key("ctrl+v")
                transferred("clipboard:copy.txt", False)

                start = point("dragged.txt ", False)
                end = point("local-folder", True)
                ui.xdo("mousemove", "--window", ui.window, *start, "mousedown", 1)
                try:
                    for step in range(1, 13):
                        x, y = (a + (b - a) * step // 12 for a, b in zip(start, end))
                        ui.xdo("mousemove", "--window", ui.window, x, y)
                        time.sleep(.04)
                finally:
                    ui.xdo("mouseup", 1)
                dragged = home / "local-folder" / "dragged.txt "
                ui.wait("dragging a remote file into the selected local folder", lambda:
                        dragged.is_file() and dragged.read_text() == remote["dragged.txt "])
                assert not (home / "dragged.txt ").exists()
                print("Dropped file kept its final space and landed in the selected folder.", flush=True)
                return

            if scenario == "transfer-retry-download":
                destination = home / "local-folder"
                destination.chmod(0o555)
                target = destination / "remote-list-down.txt"
                journal = profile / "sftp-transfer-center.json"
                def task(status):
                    if journal.exists():
                        return next((r for r in json.loads(journal.read_text())["tasks"]
                                     if r["sourcePath"].endswith("/" + target.name) and r["status"] == status), None)
                try:
                    click_row("local-folder", "list item", True)
                    ui.wait("local pane entered protected folder", lambda: not ui.find("list item", "local-folder"))
                    click_row(target.name, "list item", False)
                    failed = ui.wait("permission failure during SSH to local download", lambda: task("failed"))
                    assert "permission" in failed["error"].lower() and not target.exists(), failed
                finally:
                    destination.chmod(0o755)
                target.write_bytes(b"independent local file")
                if not ui.find("button", "Retry"):
                    ui.click(74, 783)
                ui.click_control("button", "Retry")
                from sftp_retry_keys import decide_conflict
                decide_conflict(ui, "dual", "Duplicate", False, filename=target.name)
                done = ui.wait("retried download completed in original row", lambda: task("completed"))
                duplicate = destination / "remote-list-down (copy).txt"
                assert done["id"] == failed["id"] and done["targetPath"] == str(duplicate)
                assert duplicate.read_bytes() == remote[target.name].encode()
                assert target.read_bytes() == b"independent local file"
                assert docker("exec", container, "cat", "/home/nctclone/" + target.name) == remote[target.name].strip()
                print("Remote to local Retry Duplicate preserved source and unrelated target and published the exact copy.", flush=True)
                return

            if scenario == "transfer-retry":
                decision = os.environ.get("NETCATTY_SFTP_RETRY_DECISION", "Skip")
                surface = os.environ.get("NETCATTY_SFTP_RETRY_SURFACE", "dual")
                source_kind = os.environ.get("NETCATTY_SFTP_RETRY_SOURCE", "pane")
                assert decision in ("direct", "Stop", "Skip", "Duplicate", "Replace") and surface in ("dual", "vault", "ssh")
                assert source_kind in ("pane", "clipboard")
                if source_kind == "clipboard":
                    from sftp_sidebar_clipboard import offer_file

                    offer_file(home / "retry-file.txt")
                    box = locate("retry-target", "list item", False)
                    ui.click(box.x + 65, box.y + box.height // 2)
                    ui.key("ctrl+v")
                    ui.control("dialog", "Upload clipboard files?")
                    ui.click_control("button", "Upload")
                else:
                    click_row("retry-target", "list item", False)
                    ui.wait("entered the read-only destination", lambda: ui.find("list item", "retry-target") is None)
                    click_row("retry-file.txt", "list item", True)
                journal = profile / "sftp-transfer-center.json"

                def failed_transfer():
                    if not journal.is_file():
                        return None
                    return next((task for task in json.loads(journal.read_text()).get("tasks", [])
                                 if task.get("fileName") == "retry-file.txt" and task.get("status") == "failed"), None)

                failed = ui.wait("failed upload recorded on disk", failed_transfer)
                assert "permission" in failed["error"].lower(), failed
                if os.environ.get("NETCATTY_SFTP_RETRY_HIDDEN") == "1":
                    from sftp_retry_peer import collapse_owner_queue
                    collapse_owner_queue(ui)
                observer = None
                if surface in ("vault", "ssh"):
                    ui.key("ctrl+1")
                    ui.control("frame", "Vaults")
                    if surface == "ssh":
                        from sftp_retry_keys import open_ssh_sidebar
                        open_ssh_sidebar(ui, docker, container, host["label"])
                        if os.environ.get("NETCATTY_SFTP_RETRY_PEER") == "1":
                            from sftp_retry_peer import open_observer
                            ui, observer = open_observer(ui, host["label"])
                    ui.click_control("button", "File Transfers")
                elif not ui.find("button", "Retry"):
                    ui.click(74, 783)
                retry = ui.control("button", "Retry")
                bounds = retry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                print(f"{surface} Retry {bounds.width}×{bounds.height} px", flush=True)
                expected_size = 24 if surface == "dual" else 32
                assert (bounds.width, bounds.height) == (expected_size, expected_size)
                target = "/home/nctclone/retry-target/retry-file.txt"
                docker("exec", container, "test", "!", "-e", target)
                docker("exec", container, "chown", "nctclone", "/home/nctclone/retry-target")

                def finished(status):
                    return next((task for task in json.loads(journal.read_text()).get("tasks", [])
                                 if task["id"] == failed["id"] and task["status"] == status), None)

                if decision == "direct":
                    ui.click_control("button", "Retry")
                    done = ui.wait("missing destination was created under the original task", lambda: finished("completed"))
                    assert done["targetPath"] == target
                    assert docker("exec", container, "cat", target) == "retry source bytes"
                    assert not ui.find("button", "Duplicate")
                    print(f"{surface} Retry created the previously missing target with exact bytes.", flush=True)
                    return

                docker("exec", "-i", "-u", "nctclone", container, "sh", "-ec", 'cat > "$1"',
                       "sh", target, input="independent remote file\n")

                def checked_target():
                    return docker("exec", container, "cat", "/tmp/netcatty-sftp-requests.log").count(
                        f'lstat name "{target}"'
                    )

                prior_checks = 0 if retry_scp else checked_target()
                ui.click_control("button", "Retry")
                if not retry_scp:
                    ui.wait("Retry checked the existing file on the SSH server", lambda: checked_target() > prior_checks)
                from sftp_retry_keys import decide_conflict
                assert docker("exec", container, "cat", target) == "independent remote file"
                decide_conflict(ui, surface, decision, os.environ.get("NETCATTY_SFTP_RETRY_KEYS") == "1", observer=observer)

                if decision in ("Stop", "Skip"):
                    ui.wait(f"{decision} recorded the original row as cancelled", lambda: finished("cancelled"))
                    ui.wait("cancelled transfer has no Retry action", lambda: not ui.find("button", "Retry"))
                    if surface in ("vault", "ssh"):
                        ui.control("button", "Dismiss")
                    assert docker("exec", container, "cat", target) == "independent remote file"
                elif decision == "Duplicate":
                    duplicate = "/home/nctclone/retry-target/retry-file (copy).txt"
                    done = ui.wait("Duplicate completed the original row", lambda: finished("completed"))
                    assert done["targetPath"] == duplicate
                    if retry_scp:
                        assert docker("exec", container, "cat", "/tmp/retry-link-command") == duplicate
                        print("OpenSSH SCP published with exclusive link.", flush=True)
                    assert docker("exec", container, "cat", duplicate) == "retry source bytes"
                    assert docker("exec", container, "cat", target) == "independent remote file"
                else:
                    ui.wait("Replace completed the original row", lambda: finished("completed"))
                    assert docker("exec", container, "cat", target) == "retry source bytes"
                assert (home / "retry-file.txt").read_text() == "retry source bytes\n"
                print(f"{surface} {source_kind} Retry {decision} used the original row with the expected remote bytes.", flush=True)
                return

            if scenario == "changed-port":
                from sftp_recovery_checks import edited_port

                edited_port(ui, locate, docker, openssh, container, port, password, profile)
                return
            if scenario == "os-file-clipboard":
                source = home / "part #一.bin"
                directory = home / "input folder"
                paths = [source.as_uri(), directory.as_uri(), source.as_uri(), (home / "missing.txt").as_uri()]
                payload = ("\r\n".join(paths) + "\r\n").encode()
                subprocess.run(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-in"],
                               input=payload, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
                assert subprocess.check_output(["xclip", "-selection", "clipboard", "-target", "text/uri-list", "-out"]) == payload
                folder = locate("remote-folder", "list item", False)
                destination = "/home/nctclone/remote-folder/"
                files = [source, directory / "nested file.bin"]

                def open_confirmation():
                    ui.click(folder.x + 65, folder.y + folder.height // 2)
                    ui.key("ctrl+v")
                    return ui.control("dialog", "Upload clipboard files?")

                dialog = open_confirmation()
                cancel = ui.control("button", "Cancel")
                upload = ui.control("button", "Upload")

                def find_label(value):
                    for node in ui.elements():
                        if node.get_role_name() == "label":
                            actual = node.get_name()
                            if not actual and node.get_text_iface():
                                actual = ui.atspi.Text.get_text(node, 0, -1)
                            if actual == value:
                                return node
                    return None

                path = find_label(destination.rstrip("/"))
                if not path:
                    print("Clipboard AX labels", [(n.get_role_name(), n.get_name(), ui.atspi.Text.get_text(n, 0, -1) if n.get_text_iface() else None)
                                                  for n in ui.elements() if n.get_role_name() in ("label", "static", "text")], flush=True)
                assert path and find_label(source.name) and find_label(directory.name)
                assert not find_label("missing.txt")
                for name, node in [("dialog", dialog), ("Cancel", cancel), ("Upload", upload), ("destination", path)]:
                    bounds = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    print(f"File clipboard {name} {bounds.width}×{bounds.height} px", flush=True)
                ui.wait("Cancel has initial keyboard focus", lambda: ui.control("button", "Cancel").get_state_set().contains(ui.atspi.StateType.FOCUSED))
                ui.key("Return")
                ui.wait("Enter on Cancel closed clipboard confirmation", lambda: not ui.find("dialog", "Upload clipboard files?"))
                open_confirmation()
                ui.key("Escape")
                ui.wait("Escape closed clipboard confirmation", lambda: not ui.find("dialog", "Upload clipboard files?"))
                open_confirmation()
                ui.click_control("button", "Cancel")
                ui.wait("cancel closed clipboard confirmation", lambda: not ui.find("dialog", "Upload clipboard files?"))
                for item in files:
                    target = destination + item.relative_to(home).as_posix()
                    assert docker("exec", container, "sh", "-c", 'test ! -e "$1" && printf absent', "sh", target) == "absent"
                open_confirmation()
                ui.key("Tab")
                ui.wait("Tab focused Upload", lambda: ui.control("button", "Upload").get_state_set().contains(ui.atspi.StateType.FOCUSED))
                ui.key("Return")
                for item in files:
                    target = destination + item.relative_to(home).as_posix()
                    expected = hashlib.sha256(item.read_bytes()).hexdigest()
                    ui.wait(f"uploaded exact bytes for {item.name}", lambda:
                            docker("exec", container, "sh", "-c", 'test ! -f "$1" || sha256sum "$1"', "sh", target).split()[:1] == [expected])
                assert docker("exec", container, "sh", "-c", 'test ! -e "$1" && printf absent', "sh", "/home/nctclone/" + source.name) == "absent"
                print("Real X11 text/uri-list upload preserved the selected remote directory and exact bytes of a file and a nested file.", flush=True)

                row = locate("remote-list-down.txt", "list item", False)
                ui.open_menu(row.x + 65, row.y + row.height // 2, "Rename")
                ui.click_control("menu item", "Rename")
                ui.control("dialog", "Rename")
                ui.click_control("entry", "remote-list-down.txt")
                ui.key("ctrl+a")
                ui.type_text("renamed-through-dialog.txt")
                ui.click_control("button", "Rename")
                ui.wait("accessible Rename action used the same SFTP channel", lambda:
                        docker("exec", container, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", "/home/nctclone/renamed-through-dialog.txt")
                        == remote["remote-list-down.txt"].strip())
                print("Mouse Rename exposed a named action and preserved the original remote bytes.", flush=True)
                return

            if scenario:
                from sftp_recovery_checks import parent_navigation, reopen_channel, same_host

                if scenario == "parents":
                    parent_navigation(ui, locate, click_row, docker, container, home, local, remote)
                elif scenario == "vault":
                    reopen_channel(ui, locate, click_row, docker, container, home, local)
                elif scenario == "same-host":
                    locate("remote-folder", "list item", False)
                    same_host(ui, locate, click_row, docker, container, host, remote)
                else:
                    raise ValueError(f"Unknown NETCATTY_SFTP_RECOVERY scenario {scenario}")
                return

            click_row("local-list-up.txt","list item",True)
            transferred("local-list-up.txt",True)
            click_row("remote-list-down.txt","list item",False)
            transferred("remote-list-down.txt",False)
            click_row("menu-down.txt","list item",False,menu=True)
            transferred("menu-down.txt",False)

            for left, folder in ((True,"local-folder"),(False,"remote-folder")):
                rect=locate(folder,"list item",left)
                # Toolbar row follows the 32px SFTP tabs and the first 28px path row.
                ui.click(rect.x+20+26,109)
                click_row(folder,"tree item",left)
                print("Expanded",folder,flush=True)
            click_row("local-tree-up.txt","tree item",True)
            transferred("local-folder/local-tree-up.txt",True)
            click_row("remote-tree-down.txt","tree item",False)
            transferred("remote-folder/remote-tree-down.txt",False)

            for left, folder, child in ((True,"local-folder","local-tree-up.txt"),
                                        (False,"remote-folder","remote-tree-down.txt")):
                rect=locate(folder,"tree item",left)
                ui.click(rect.x+20+26,109)
                click_row(folder,"list item",left)
                locate(child,"list item",left)
                print("Double-click in the list navigated into",folder,flush=True)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        with openssh() as (_, port, _, password):
            env = {**os.environ, "NETCATTY_REFERENCE_SSH_PORT":str(port),
                   "NETCATTY_REFERENCE_SSH_PASSWORD":password}
            subprocess.run(["xvfb-run","-a","node",
                str(Path(__file__).with_name("sftp-file-menu-reference.cjs")),
                str(Path(sys.argv[2]).resolve()),"--transfer"],env=env,check=True)
    else:
        run_private(exercise,__doc__)
