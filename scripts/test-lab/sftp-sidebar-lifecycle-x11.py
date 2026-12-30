"""Exercise sidebar browse-channel lifetime against a disposable real SSH server."""

from contextlib import nullcontext
from pathlib import Path
import hashlib
import json
import os
import runpy
import subprocess
import time
import sys
import tempfile

from native_x11 import native_window, run_private

HERE = Path(__file__).resolve().parent
ssh = runpy.run_path(str(HERE / "remote-copy-x11.py"))
docker = ssh["docker"]


def exercise(binary, profile, reference=None):
    mode = os.environ.get("NETCATTY_SFTP_SIDEBAR_CASE", "idle")
    external_cases = mode in (
        "external-opens",
        "external-same-save",
        "external-publish-failure",
        "external-save-permission",
        "external-save-target-change",
        "external-cross-source",
        "external-failure",
        "external-close-pending",
    )
    dual = external_cases and os.environ.get("NETCATTY_SFTP_EXTERNAL_SURFACE") == "dual"
    assert not (dual and mode in ("external-close-pending", "external-cross-source")), (
        "Pending-close probes the terminal tab."
    )
    assert mode in (
        "os-file-clipboard",
        "clipboard-retry",
        "idle",
        "editor",
        "external",
        "transfer",
        "split",
        "pending",
        "peer",
        "external-off",
        "external-opens",
        "external-same-save",
        "external-publish-failure",
        "external-save-permission",
        "external-save-target-change",
        "external-cross-source",
        "external-failure",
        "external-close-pending",
    )
    with ssh["openssh"](log_sftp=True) as (container, port, other_port, password):
        if os.environ.get("NETCATTY_SFTP_CROSS_PORT") == "same":
            other_port = port
        host = dict(
            id="side",
            label="Sidebar SSH",
            protocol="ssh",
            hostname="127.0.0.1",
            port=port,
            username="nctclone",
            password=password,
            authMethod="password",
            tags=[],
        )
        docker(
            "exec",
            "-u",
            "nctclone",
            container,
            "sh",
            "-c",
            "cd && echo ordered > last-proof.txt && mkdir nested && echo inside > nested/inside.txt",
        )
        if mode == "clipboard-retry":
            docker("exec", container, "mkdir", "-m", "755", "/home/nctclone/retry-target")
        opener = "builtin-editor"
        if mode in ("external", "external-off"):
            opener = str(profile / "external-editor")
            Path(opener).write_text(
                '#!/bin/sh\nout=$(dirname "$0")\nprintf "%s" "$1" > "$out/local-path"\n'
                'while [ ! -f "$out/edit-now" ]; do sleep .05; done\n'
                'printf "%s" "hidden-external-change" > "$1"\n'
            )
            Path(opener).chmod(0o700)
        if mode in (
            "external-opens",
            "external-failure",
            "external-close-pending",
            "external-same-save",
            "external-publish-failure",
            "external-save-permission",
            "external-save-target-change",
            "external-cross-source",
        ):
            opener = str(profile / "external-editor")
            Path(opener).write_bytes(
                (HERE / "sftp-external-open-recorder.py").read_bytes()
            )
            Path(opener).chmod(0o700)
            docker(
                "exec",
                "-u",
                "nctclone",
                container,
                "sh",
                "-c",
                "cd && echo one > opens-probe.txt && echo other > other-open.txt",
            )
        if mode == "external-opens" and os.environ.get("NETCATTY_SFTP_TEMP_NAME"):
            docker("exec", "-u", "nctclone", container, "cp", "/home/nctclone/last-proof.txt",
                   "/home/nctclone/report:notes?.txt")
        if mode == "external-save-permission":
            docker(
                "exec",
                container,
                "sh",
                "-eu",
                "-c",
                "chown root:root /home/nctclone /home/nctclone/opens-probe.txt; chmod 0777 /home/nctclone; chmod 0666 /home/nctclone/opens-probe.txt",
            )
        if mode == "external-publish-failure":
            docker("exec", container, "touch", "/tmp/netcatty-file-size-limit")
        if mode == "external-opens":
            docker(
                "exec",
                "-u",
                "nctclone",
                container,
                "sh",
                "-c",
                "cd && dd if=/dev/zero bs=1M count=12 status=none >> opens-probe.txt",
            )
        if mode == "external-close-pending":
            docker(
                "exec",
                "-u",
                "nctclone",
                container,
                "sh",
                "-c",
                "cd && dd if=/dev/zero of=pending-open.txt bs=1M count=12 status=none",
            )
        if mode == "transfer":
            docker(
                "exec",
                "-u",
                "nctclone",
                container,
                "sh",
                "-c",
                "cd && dd if=/dev/urandom of=park-transfer.bin bs=1M count=24 status=none",
            )
        if mode in (
            "transfer",
            "external-opens",
            "external-close-pending",
            "external-same-save",
            "external-publish-failure",
            "external-save-permission",
            "external-save-target-change",
            "external-cross-source",
        ):
            docker(
                "cp",
                str(HERE / "sftp-sidebar-read-gate.py"),
                container + ":/usr/local/bin/log-sftp",
            )
            docker("exec", container, "chmod", "755", "/usr/local/bin/log-sftp")
            if mode in (
                "external-same-save",
                "external-publish-failure",
                "external-save-permission",
                "external-save-target-change",
                "external-cross-source",
            ):
                docker("exec", container, "touch", "/tmp/netcatty-gated-write")
            elif mode != "transfer":
                target = (
                    "pending-open.txt"
                    if mode == "external-close-pending"
                    else "opens-probe.txt"
                )
                docker(
                    "exec",
                    "-i",
                    container,
                    "tee",
                    "/tmp/netcatty-gated-read-path",
                    input="/home/nctclone/" + target,
                )
        if mode == "pending":
            docker(
                "exec",
                "-i",
                container,
                "sh",
                "-eu",
                input="""mv /usr/local/bin/log-sftp /usr/local/bin/park-real
cat >/usr/local/bin/log-sftp <<'SH'
#!/bin/sh
if test -e /tmp/hold-side; then
  echo $$ > /tmp/entered-side
  while test -e /tmp/hold-side; do sleep .05; done
fi
exec /usr/local/bin/park-real
SH
chmod +x /usr/local/bin/log-sftp
touch /tmp/hold-side
""",
            )
        if reference:
            checkout, dist = map(Path, reference)
            # Vite's output can omit the copy of Monaco added by the release package step.
            assets = profile / "renderer"
            assets.mkdir()
            for file in dist.resolve().iterdir():
                (assets / file.name).symlink_to(file)
            if not (assets / "monaco").exists():
                (assets / "monaco").mkdir()
                (assets / "monaco/vs").symlink_to(
                    checkout.resolve() / "node_modules/monaco-editor/min/vs"
                )
            spec = {
                "container": container,
                "port": port,
                "otherPort": other_port,
                "password": password,
                "out": str(profile),
                "mode": mode,
                "surface": "dual" if dual else "sidebar",
            }
            subprocess.run(
                [
                    "dbus-run-session",
                    "--",
                    "xvfb-run",
                    "-a",
                    "-s",
                    "-screen 0 1440x1000x24",
                    "node",
                    str(HERE / "session-window-reference.cjs"),
                    str(checkout),
                    str(assets),
                ],
                env={
                    **os.environ,
                    **({"HOME": str(profile)} if external_cases else {}),
                    "NETCATTY_SFTP_SIDEBAR_SPEC": json.dumps(spec),
                },
                check=True,
            )
            return
        (profile / "vault.json").write_text(
            json.dumps(
                {
                    "schemaVersion": 1,
                    "payload": {
                        "hosts": [
                            host,
                            dict(
                                host,
                                id="second-host",
                                label="Second SSH",
                                port=other_port,
                            ),
                        ]
                        if mode == "external-cross-source"
                        else [host],
                        "keys": [],
                        "snippets": [],
                        "syncedAt": 0,
                    },
                }
            )
        )
        (profile / "settings.json").write_text(
            json.dumps(
                {
                    "settings": {
                        "fileAssociations": [{"extension": "txt", "opener": opener}],
                        "sftpAutoSync": mode != "external-off",
                        "sftpFollowTerminalCwd": False,
                        "sftpDefaultViewMode": "list",
                        "sftpDoubleClickBehavior": "open",
                        "terminalSettings": {"verifyHostKeys": False},
                    }
                }
            )
        )

        def remote(path):
            return docker(
                "exec", container, "sh", "-c", 'test ! -e "$1" || cat "$1"', "sh", path
            )

        def workers():
            return set(
                docker(
                    "exec", container, "sh", "-c", "ps -C sftp-server -o pid= || true"
                ).split()
            )

        if mode == "transfer":
            dest = profile / "choices" / "downloads"
            dest.mkdir(parents=True)
            bookmarks = Path(os.environ["XDG_CONFIG_HOME"]) / "gtk-3.0/bookmarks"
            bookmarks.parent.mkdir(exist_ok=True)
            bookmarks.write_text(dest.parent.as_uri() + " Sidebar test folders\n")
        portal = (
            runpy.run_path(str(HERE / "note-export-x11.py"))["desktop_portal"]()
            if mode == "transfer"
            else nullcontext()
        )
        with portal, native_window(binary) as ui:
            rect = lambda n: n.get_component_iface().get_extents(
                ui.atspi.CoordType.WINDOW
            )

            def point(n):
                b = rect(n)
                return (b.x + b.width // 2, b.y + b.height // 2)

            def open_sidebar():
                x, y = point(ui.control("toggle button", "Compose Bar"))
                ui.click(x - 52, y)

            def close_sidebar():
                ui.click_control("button", "Close panel")
                ui.wait(
                    "source's file panel hidden",
                    lambda: not any(
                        (
                            n.get_name() in ("last-proof.txt", "inside.txt")
                            and n.get_role_name() != "page tab"
                            and rect(n).x > 750
                            and rect(n).y > 100
                        )
                        for n in ui.elements()
                    ),
                )

            def shell(label):
                path = "/tmp/side-pty-" + label
                ui.click(330, 380)
                ui.type_text('printf \'%s\\n\' "$$" "$SSH_CONNECTION" > ' + path)
                ui.key("Return")
                return ui.wait("source SSH shell wrote " + label, lambda: remote(path))

            def item(name, action):
                x, y = point(ui.control(None, name))
                ui.open_menu(x, y, action)
                if external_cases and action == "Open":
                    row = rect(ui.control("menu item", action))
                    assert row.height == 32, row.height
                    print(f"Open menu row {row.width}×{row.height} px", flush=True)
                ui.click_control("menu item", action)

            def doc(text):
                return next(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "entry"
                        and n.get_text_iface()
                        and ui.atspi.Text.get_text(n, 0, -1) == text
                        and rect(n).width > 0
                    ),
                    None,
                )

            if dual:
                card = ui.control("button", host["label"])
                x, y = point(card)
                ui.open_menu(x, y, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")
            else:
                ui.key("ctrl+j")
                search = ui.control("entry", "Search hosts or tabs")
                ui.type_text(host["label"])
                ui.wait(
                    "entered host",
                    lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"],
                )
                time.sleep(0.18)
                ui.key("Return")
                ui.control("toggle button", "Compose Bar")
                ui.wait(
                    "server shell started",
                    lambda: "Starting session: shell"
                    in remote("/tmp/remote-copy-sshd.log"),
                )
                time.sleep(0.4)
                shell_id = shell("before")
            if mode == "pending":
                open_sidebar()
                gated = ui.wait(
                    "first side subsystem reached held handshake",
                    lambda: remote("/tmp/entered-side"),
                )
                close_sidebar()
                docker("exec", container, "rm", "/tmp/hold-side")
                ui.wait(
                    "late result closed exact old worker",
                    lambda: docker(
                        "exec",
                        container,
                        "sh",
                        "-c",
                        'test -d "/proc/$1" || echo gone',
                        "sh",
                        gated,
                    )
                    == "gone",
                )
                assert not workers()
                open_sidebar()
                ui.control(None, "last-proof.txt")
                assert len(workers()) == 1
                close_sidebar()
                assert shell("after") == shell_id
                print(
                    "late handshake released; reopened from same shell and TCP",
                    flush=True,
                )
                return
            if not dual:
                open_sidebar()
            ui.control(None, "last-proof.txt")
            original = workers()
            assert len(original) == 1
            print("original browse", original, flush=True)
            if mode == "clipboard-retry":
                from sftp_sidebar_clipboard import offer_file

                source = profile / "sidebar-retry.txt"
                source.write_text("source remains intact\n")
                target_dir = "/home/nctclone/retry-target"
                target = target_dir + "/" + source.name
                duplicate = target_dir + "/sidebar-retry (copy).txt"
                journal = profile / "sftp-transfer-center.json"
                offer_file(source)
                ui.click_control("list item", "retry-target")
                ui.key("ctrl+v")
                ui.control("dialog", "Upload clipboard files?")
                ui.click_control("button", "Upload")

                def recorded(status, task_id=None):
                    if not journal.exists():
                        return None
                    return next((task for task in json.loads(journal.read_text()).get("tasks", [])
                                 if task.get("sourcePath") == str(source) and task.get("status") == status
                                 and (task_id is None or task["id"] == task_id)), None)

                failed = ui.wait("SSH sidebar upload failed on unwritable destination", lambda: recorded("failed"))
                assert "permission" in failed["error"].lower(), failed
                docker("exec", container, "chown", "nctclone", target_dir)
                docker("exec", "-i", "-u", "nctclone", container, "sh", "-ec", 'cat > "$1"',
                       "sh", target, input="independent remote file\n")
                if not ui.find("button", "Retry"):
                    ui.click_control("button", "File Transfers")
                ui.click_control("button", "Retry")
                ui.control("button", "Duplicate")
                assert remote(target) == "independent remote file"
                from sftp_retry_keys import decide_conflict
                decide_conflict(ui, "sidebar", "Duplicate", keyboard=False, filename=source.name)
                completed = ui.wait("same sidebar task completed after Duplicate", lambda: recorded("completed", failed["id"]))
                assert completed["targetPath"] == duplicate
                assert remote(target) == "independent remote file" and remote(duplicate) == "source remains intact"
                assert source.read_text() == "source remains intact\n"
                print("SSH sidebar clipboard Retry preserved the independent target and wrote exact duplicate bytes.", flush=True)
                return
            if mode == "os-file-clipboard":
                import base64
                from sftp_sidebar_clipboard import paste
                source = profile / "ssh clipboard source.txt"
                source.write_text("sidebar real SSH upload")
                target = "/home/nctclone/nested/" + source.name
                def read():
                    data = docker("exec", container, "sh", "-c",
                                  'test ! -f "$1" || base64 -w0 "$1"', "sh", target)
                    return base64.b64decode(data) if data else None
                paste(ui, source, "nested", read)
                assert not remote("/home/nctclone/" + source.name)
                return
            if external_cases:

                def other_owner():
                    ui.key("ctrl+j")
                    field = ui.control(
                        "entry",
                        "Search hosts, open tabs, ssh user@host:port, or commands...",
                    )
                    ui.type_text("Second SSH")
                    ui.wait(
                        "second host search entered",
                        lambda: ui.atspi.Text.get_text(field, 0, -1) == "Second SSH",
                    )
                    time.sleep(0.2)
                    ui.key("Return")
                    ui.control("page tab", "Second SSH")
                    ui.control("toggle button", "Compose Bar")
                    open_sidebar()
                    ui.control(None, "opens-probe.txt")
                    assert len(workers()) == 2

                def close_owner():
                    if mode == "external-cross-source":
                        ui.click(*point(ui.control("page tab", "Second SSH")), 2)
                        ui.wait(
                            "second source closed",
                            lambda: ui.find("page tab", "Second SSH") is None,
                        )
                    ui.click(*point(ui.control("page tab", host["label"])), 2)
                    ui.wait(
                        "source tab closed",
                        lambda: ui.find("page tab", host["label"]) is None,
                    )

                runpy.run_path(str(HERE / "sftp-external-opens-x11.py"))["run_case"](
                    mode,
                    ui,
                    item,
                    close_owner,
                    workers,
                    remote,
                    docker,
                    container,
                    profile,
                    opener,
                    other_owner,
                )
                return
            if mode == "peer":
                source_tab = ui.control("page tab", host["label"])
                x, y = point(source_tab)
                ui.open_menu(x, y, "Duplicate Session")
                ui.click_control("menu item", "Duplicate Session")
                ui.wait(
                    "second SSH shell accepted",
                    lambda: remote("/tmp/remote-copy-sshd.log").count(
                        "Starting session: shell"
                    )
                    >= 2,
                )
                open_sidebar()
                ui.control(None, "last-proof.txt")
                second = ui.wait(
                    "independent owner's channel", lambda: workers() - original
                )
                assert len(second) == 1 and original.issubset(workers())
                close_sidebar()
                ui.wait(
                    "closed only second owner's channel", lambda: workers() == original
                )
                source_tabs = sorted(
                    (
                        n
                        for n in ui.elements()
                        if n.get_role_name() == "page tab"
                        and host["label"] in n.get_name()
                    ),
                    key=lambda n: rect(n).x,
                )
                assert len(source_tabs) == 2
                ui.click(*point(source_tabs[0]))
                ui.control(None, "last-proof.txt")
                assert workers() == original
                close_sidebar()
                ui.wait("released first owner", lambda: not workers())
            elif mode == "editor":
                item("last-proof.txt", "Edit")
                entry = ui.wait("remote editor loaded", lambda: doc("ordered\n"))
                ui.click(*point(entry))
                ui.key("ctrl+a")
                ui.type_text("dirty-sidebar")
                ui.wait("dirty draft", lambda: doc("dirty-sidebar"))
                ui.click_control("button", "Maximize")
                ui.control("page tab", "last-proof.txt")
                # Use the actual source tab, whose object is stable across editor promotion.
                ui.click_control("page tab", host["label"])
                ui.control(None, "last-proof.txt")
                close_sidebar()
                assert workers() == original
                assert remote("/home/nctclone/last-proof.txt") == "ordered"
                ui.click_control("page tab", "last-proof.txt")
                entry = ui.wait(
                    "dirty editor survived closing its source panel",
                    lambda: doc("dirty-sidebar"),
                )
                ui.click(*point(entry))
                ui.key("ctrl+s")
                ui.wait(
                    "draft saved through hidden owner",
                    lambda: remote("/home/nctclone/last-proof.txt") == "dirty-sidebar",
                )
                ui.key("ctrl+w")
                ui.wait(
                    "closed clean editor",
                    lambda: ui.find("page tab", "last-proof.txt") is None,
                )
                ui.wait("released after editor closed", lambda: not workers())
                ui.click_control("page tab", host["label"])
            elif mode in ("external", "external-off"):
                item("last-proof.txt", "Open")
                marker = profile / "local-path"
                temp = ui.wait(
                    "external process received the downloaded path",
                    lambda: Path(marker.read_text())
                    if marker.is_file() and marker.read_text()
                    else None,
                )
                assert temp.read_text() == "ordered\n"
                close_sidebar()
                assert temp.is_file() and workers() == original
                (profile / "edit-now").touch()
                ui.wait(
                    "external program edited the temp file",
                    lambda: temp.read_text() == "hidden-external-change",
                )
                if mode == "external-off":
                    time.sleep(1)
                    assert remote("/home/nctclone/last-proof.txt") == "ordered"
                    assert "flags WRITE" not in remote(
                        "/tmp/netcatty-sftp-requests.log"
                    )
                else:
                    ui.wait(
                        "hidden source synchronized external changes",
                        lambda: remote("/home/nctclone/last-proof.txt")
                        == "hidden-external-change",
                    )
            elif mode == "transfer":
                item("park-transfer.bin", "Download")
                chooser = ui.wait(
                    "actual folder chooser",
                    lambda: next(
                        (
                            line
                            for line in ui.xdo(
                                "search", "--onlyvisible", "--name", "."
                            ).split()
                            if line != ui.window
                            and ui.xdo("getwindowname", line)
                            in (
                                "Select Folder",
                                "Open Folder",
                                "Open File",
                                "Download here",
                                "Open Files",
                            )
                        ),
                        None,
                    ),
                )
                ui.xdo("windowraise", chooser, "windowfocus", "--sync", chooser)
                gtk = runpy.run_path(str(HERE / "note-export-chooser.py"))
                frame = ui.wait(
                    "GTK Open Folder", lambda: gtk["gtk_title"]("Open Folder")
                )
                place = ui.wait(
                    "test bookmark in stock chooser",
                    lambda: gtk["find"](frame, "label", "Sidebar test folders"),
                )
                gtk["click"](place)

                def download_folder():
                    files = gtk["find"](frame, "table", "Files")
                    if files and files.get_table_iface():
                        table = files.get_table_iface()
                        if table.get_n_rows() == 1:
                            return table.get_accessible_at(0, 0)

                row = ui.wait(
                    "sole downloads directory in private bookmarked parent",
                    download_folder,
                )
                gtk["click"](row)

                def choose():
                    button = gtk["find"](frame, "button", "Download here")
                    if button and button.get_state_set().contains(
                        ui.atspi.StateType.SENSITIVE
                    ):
                        gtk["activate"](button)
                        return True

                ui.wait("selected download directory", choose)
                ui.wait(
                    "GTK folder chooser accepted",
                    lambda: not gtk["gtk_title"]("Open Folder"),
                )
                held = ui.wait(
                    "OpenSSH worker opened transfer file",
                    lambda: remote("/tmp/stalled-transfer"),
                )
                ui.xdo("windowfocus", "--sync", ui.window)
                close_sidebar()
                assert original.issubset(workers()) and held in workers()
                docker("exec", container, "kill", "-CONT", held)
                output = dest / "park-transfer.bin"
                ui.wait(
                    "complete downloaded file",
                    lambda: output.is_file()
                    and output.stat().st_size == 24 * 1024 * 1024,
                )
                assert (
                    hashlib.sha256(output.read_bytes()).hexdigest()
                    == docker(
                        "exec",
                        container,
                        "sha256sum",
                        "/home/nctclone/park-transfer.bin",
                    ).split()[0]
                )
                ui.wait(
                    "hidden browse channel released after download",
                    lambda: original.isdisjoint(workers()),
                )
            elif mode == "split":
                ui.click_control("button", "Split top and bottom")
                option = ui.wait(
                    "History item in split menu",
                    lambda: next(
                        (
                            n
                            for n in ui.elements()
                            if n.get_name() == "History"
                            and n.get_role_name() == "button"
                            and rect(n).y > 82
                        ),
                        None,
                    ),
                )
                ui.click(*point(option))
                ui.control("entry", "Search history...")
                assert workers() == original
                ui.click_control("button", "Close split: SFTP")
                ui.control("entry", "Search history...")
                ui.wait("closed only SFTP pane", lambda: original.isdisjoint(workers()))
                ui.click_control("button", "SFTP")
                ui.control(None, "last-proof.txt")
                assert original.isdisjoint(workers())
                close_sidebar()
            else:
                ui.click_control("button", "History")
                ui.control("entry", "Search history...")
                assert workers() == original
                ui.click_control("button", "SFTP")
                ui.control(None, "last-proof.txt")
                assert workers() == original
                item("nested", "Open")
                ui.control(None, "inside.txt")
                close_sidebar()
                ui.wait("released idle worker", lambda: not workers())
                open_sidebar()
                ui.control(None, "inside.txt")
                assert workers().isdisjoint(original)
                close_sidebar()
            assert shell("after") == shell_id
            if mode in ("external", "external-off"):
                ui.click(*point(ui.control("page tab", host["label"])), 2)
                ui.wait(
                    "closed source SSH tab",
                    lambda: ui.find("page tab", host["label"]) is None,
                )
                ui.wait(
                    "removed hidden owner's external temp", lambda: not temp.exists()
                )
                ui.wait(
                    "closed hidden owner's old browse channel", lambda: not workers()
                )
                print(
                    "source tab closure removed external temp and browse worker",
                    flush=True,
                )
            print(
                mode, "passed, same shell PID and SSH connection", shell_id, flush=True
            )


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--reference":
        with tempfile.TemporaryDirectory(
            prefix="netcatty-sidebar-lifecycle-"
        ) as directory:
            exercise(None, Path(directory), sys.argv[2:])
    else:
        run_private(
            exercise,
            "sftp-sidebar-lifecycle-x11.py BINARY | --reference ELECTRON_CHECKOUT DIST",
        )
