import datetime, os, json, pty, subprocess, re, time, runpy, sys
from pathlib import Path

LIB = Path(__file__).resolve().parent
sys.path.insert(0, str(LIB))
from session_export_filters import check_filters
from native_x11 import native_window, run_private

portal = runpy.run_path(str(LIB / "note-export-x11.py"))["desktop_portal"]
g = runpy.run_path(str(Path(__file__).with_name("note-export-chooser.py")))


def exercise(binary, profile):
    master, slave = pty.openpty()
    cmd = "printf 'BEGIN\\n\\033[31mVISIBLE <&> 中😺  \\033[0m\\n\\nold\\rnew\\nEND\\n'"
    child = subprocess.Popen(
        ["/bin/bash", "--noprofile", "--norc", "-c", cmd],
        stdin=slave,
        stdout=slave,
        stderr=slave,
    )
    os.close(slave)
    chunks = []
    while True:
        try:
            block = os.read(master, 8192)
        except OSError:
            break
        if not block:
            break
        chunks.append(block)
    os.close(master)
    assert child.wait() == 0
    raw = b"".join(chunks)
    print("Raw real Bash PTY", repr(raw), flush=True)
    log = {
        "id": "bash-capture",
        "sessionId": "bash",
        "hostId": "bash",
        "hostLabel": "Replay: Bash",
        "hostname": "localhost",
        "username": "fixture",
        "protocol": "local",
        "startTime": int(datetime.datetime(2020, 1, 2, 3, 4, 5).timestamp() * 1000),
        "endTime": int(datetime.datetime(2020, 1, 2, 3, 4, 20).timestamp() * 1000),
        "localUsername": "fixture",
        "localHostname": "desk",
        "saved": True,
        "terminalData": raw.decode(),
    }
    (profile / "vault.json").write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "payload": {"hosts": [], "snippets": [], "syncedAt": 0},
                "connectionLogs": [log],
            }
        )
    )
    with portal(), native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.click_control("button", "Logs")
        ui.wait(
            "Logs section replaced Hosts",
            lambda: not ui.find(
                "entry",
                "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...",
            ),
        )
        # The replay table row and header Export action currently have no accessible names.
        # native_window fixes the viewport at 1280x800. Confirm each resulting modal by name.
        ui.click(475, 145)
        ui.control("frame", "Log: Local")

        def chooser():
            return next(
                (
                    n
                    for n in g["nodes"](g["Atspi"].get_desktop(0))
                    if n.get_role_name() == "file chooser" and g["showing"](n)
                ),
                None,
            )

        def save(ext, action="save"):
            failure = os.environ.get("NETCATTY_EXPORT_WRITE_FAILURE") == "1"
            directory = profile / "write-probe" if failure else profile
            dest = directory / ("recorded." + ext)
            ui.click(1045, 55)
            popup = ui.wait("Replay Export GTK", chooser)
            suggested = "Replay_ Bash_2020-01-02T03-04-05.txt"
            selected = {
                "txt": "Text Files",
                "log": "Log Files",
                "html": "HTML Files",
            }.get(ext)
            check_filters(
                g,
                popup,
                parent=ui.window,
                select="All Files" if action == "cancel" else selected,
            )
            if action == "deny_write":
                try:
                    g["deny_after_selection"](popup, suggested, dest, ui.process.pid)
                    ui.wait(
                        "replay shows the actual write error",
                        lambda: any(
                            "Permission denied" in item.get_name()
                            for item in ui.elements()
                        ),
                    )
                    assert not list(directory.iterdir())
                finally:
                    directory.chmod(0o700)
            else:
                g["operate"](
                    popup.get_name(), suggested, str(dest), action, set_filename=True
                )
            ui.xdo("windowfocus", "--sync", ui.window)
            if action in ("save", "accept"):
                ui.wait("written replay", dest.is_file)
            return dest

        if os.environ.get("NETCATTY_EXPORT_WRITE_FAILURE") == "1":
            save("log", "deny_write")
            assert save("log").read_bytes() == raw
            print(
                "Replay export reported a real write error and retried successfully.",
                flush=True,
            )
            return

        for ext in ("txt", "log", "html"):
            out = save(ext).read_bytes()
            print("replay extension", ext, len(out), flush=True)
            if ext == "log":
                assert out == raw
            if ext == "txt":
                assert b"new" in out and b"old" not in out and b"\x1b[" not in out
            if ext == "html":
                assert b"&lt;&amp;&gt;" in out and b"\x1b[" not in out
        assert not save("cancel", "cancel").exists()
        existing = profile / "recorded.log"
        existing.write_bytes(b"KEEP")
        save("log", "decline")
        assert existing.read_bytes() == b"KEEP"
        save("log", "accept")
        assert existing.read_bytes() == raw
        print(
            "Native Vault replay saved actual PTY in TXT, ANSI LOG, escaped HTML; cancel and overwrite passed.",
            flush=True,
        )


if __name__ == "__main__":
    run_private(exercise, "replay-export-x11.py /path/to/native")
