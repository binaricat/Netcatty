import json, os, sys, time, runpy, re, subprocess
from pathlib import Path

LIB = Path(__file__).resolve().parent
sys.path.insert(0, str(LIB))
from session_export_filters import check_filters
from native_x11 import native_window, run_private

portal = runpy.run_path(str(LIB / "note-export-x11.py"))["desktop_portal"]
chooser = runpy.run_path(str(Path(__file__).with_name("note-export-chooser.py")))


def exercise(binary, profile):
    root = profile
    host = {
        "id": "export-fixture",
        "label": "Save: Bash",
        "hostname": "localhost",
        "username": "",
        "tags": [],
        "os": "linux",
        "protocol": "local",
        "localShell": "/bin/bash",
        "localShellArgs": ["--noprofile", "--norc"],
    }
    (profile / "vault.json").write_text(
        json.dumps(
            {
                "schemaVersion": 1,
                "payload": {
                    "notes": [],
                    "hosts": [host],
                    "keys": [],
                    "snippets": [],
                    "syncedAt": 0,
                },
            }
        )
    )
    script = root / "output.bash"
    script.write_text(
        "set +m; PS1='screen-end$ '; stty -echo; tty > "
        + str(root / "pty")
        + "\nfor i in {1..80}; do printf 'HISTORY-%s  \\n' \"$i\"; done\nprintf '\\033[2J\\033[H\\033[31mVISIBLE <&> 中😺  \\033[0m\\n\\nselected-word\\nold\\rnew\\n'\ntouch "
        + str(root / "ready")
        + "\n(while [ ! -f "
        + str(root / "gate")
        + " ]; do sleep .03; done; printf 'LATER-OUTPUT\\n'; touch "
        + str(root / "later")
        + ") &\n"
    )
    with portal(), native_window(binary) as ui:
        ui.control("frame", "Vaults")
        ui.key("ctrl+j")
        entry = ui.control(
            "entry", "Search hosts, open tabs, ssh user@host:port, or commands..."
        )
        ui.type_text(host["label"])
        ui.wait(
            "host query", lambda: ui.atspi.Text.get_text(entry, 0, -1) == host["label"]
        )
        ui.key("Return")
        ui.control("frame", host["label"])
        ui.wait("local PTY", ui.pty_masters)
        ui.click(500, 390)
        ui.type_text("source " + str(script))
        ui.key("Return")
        ui.wait("Bash wrote marker", (root / "ready").exists)
        print("PTY", (root / "pty").read_text().strip(), flush=True)
        measured_save_item = False

        def save(which, action="save", live=False):
            nonlocal measured_save_item
            ui.click(500, 390, 3)
            if not measured_save_item:
                control = ui.control("menu item", "Save current screen")
                bounds = control.get_component_iface().get_extents(
                    ui.atspi.CoordType.WINDOW
                )
                print(
                    f"Save current screen menu row {bounds.width}×{bounds.height} px",
                    flush=True,
                )
                measured_save_item = True
            ui.click_control("menu item", "Save current screen")
            desktop = chooser["Atspi"].get_desktop(0)
            popup = ui.wait(
                "GTK chooser",
                lambda: next(
                    (
                        n
                        for n in chooser["nodes"](desktop)
                        if n.get_role_name() == "file chooser" and chooser["showing"](n)
                    ),
                    None,
                ),
            )

            def suggested():
                for n in chooser["nodes"](popup):
                    if n.get_role_name() in ("entry", "text") and n.get_text_iface():
                        val = chooser["Atspi"].Text.get_text(n, 0, -1)
                        if re.search(r"\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d\.txt$", val):
                            return val

            initial = ui.wait("suggested timestamped TXT", suggested)
            use_filter = {".log": "Log Files", ".html": "HTML Files"}.get(
                Path(which).suffix, "Text Files"
            )
            if action == "cancel":
                use_filter = "All Files"
            filters = check_filters(chooser, popup, parent=ui.window, select=use_filter)
            if live:
                (root / "gate").touch()
                ui.wait("Bash wrote during modal", (root / "later").exists)
            print("GTK", initial, filters, which, action, flush=True)
            dest = root / which
            if action == "deny_write":
                try:
                    chooser["deny_after_selection"](
                        popup, initial, dest, ui.process.pid
                    )
                    ui.wait(
                        "permission error shown after picker accepted the filename",
                        lambda: any(
                            "Permission denied" in item.get_name()
                            for item in ui.elements()
                        ),
                    )
                    assert not list(dest.parent.iterdir())
                finally:
                    dest.parent.chmod(0o700)
            else:
                chooser["operate"](
                    popup.get_name(), initial, str(dest), action, set_filename=True
                )
            ui.xdo("windowfocus", "--sync", ui.window)
            if action in ("save", "accept"):
                ui.wait("written " + which, dest.exists)
            return dest

        if os.environ.get("NETCATTY_EXPORT_WRITE_FAILURE") == "1":
            save("write-probe/screen.txt", "deny_write")
            assert "VISIBLE <&>" in save("write-probe/screen.txt").read_text()
            print(
                "Screen export reported a real write error and retried successfully.",
                flush=True,
            )
            return

        if os.environ.get("NETCATTY_EXPORT_RESIZE") == "1":
            (root / "gate").touch()
            ui.wait("previous writer finished", (root / "later").is_file)
            device = (root / "pty").read_text().strip()

            def columns():
                return int(
                    subprocess.check_output(["stty", "-F", device, "size"]).split()[1]
                )

            wide = columns()
            ui.xdo("windowsize", ui.window, 960, 800)
            narrow = ui.wait(
                "narrower real PTY", lambda: n if (n := columns()) < wide - 5 else None
            )
            ui.xdo("windowsize", ui.window, 1280, 800)
            ui.wait("wide real PTY", lambda: columns() == wide)
            prefix = "RESIZE-" + "X" * (narrow - 8)
            resize_script = root / "resize.bash"
            resize_script.write_text(
                "wait; PS1=''; printf '\\033[2J\\033[3J\\033[H"
                + prefix
                + "    \\r\\nNEXT\\r\\n'; touch "
                + str(root / "resize-ready")
                + "\n"
            )
            ui.click(500, 390)
            ui.type_text("source " + str(resize_script))
            ui.key("Return")
            ui.wait("wide output committed", (root / "resize-ready").is_file)

            def snapshot(label):
                rows = save("resize-" + label + ".txt").read_text().split("\n")
                print(
                    "RESIZE",
                    label,
                    "cols",
                    columns(),
                    "first rows",
                    repr(rows[:5]),
                    flush=True,
                )
                return rows

            first = snapshot("wide")
            ui.xdo("windowsize", ui.window, 960, 800)
            ui.wait("real PTY shrink", lambda: columns() == narrow)
            shrunk = snapshot("narrow")
            ui.xdo("windowsize", ui.window, 1280, 800)
            ui.wait("real PTY regrow", lambda: columns() == wide)
            regrown = snapshot("regrow")
            assert first[:2] == [prefix + "    ", "NEXT"], repr(first[:3])
            assert shrunk[:3] == [prefix + " ", "   ", "NEXT"], repr(shrunk[:4])
            assert regrown[:2] == [prefix + "    ", "NEXT"], repr(regrown[:3])
            return
        for command in ("Select All", "Copy"):
            ui.click(500, 390, 3)
            ui.click_control("menu item", command)
        clip = subprocess.check_output(
            ["xclip", "-selection", "clipboard", "-o"]
        ).decode()
        assert "HISTORY-" in clip and "VISIBLE <&>" in clip, repr(clip[:120])
        print(
            "Selected current and scrollback text, clipboard",
            len(clip),
            "chars",
            flush=True,
        )
        first = save("screen.txt", live=True).read_text()
        print("physical screen:", repr(first[:190]), flush=True)
        assert (
            "HISTORY-" not in first
            and "LATER-OUTPUT" not in first
            and "selected-word\nnew" in first
            and "VISIBLE <&> 中😺" in first
        )
        assert "中😺  \n" in first and "screen-end$ " in first, repr(first)
        log = save("screen.log").read_text()
        assert "LATER-OUTPUT" in log and "\x1b[31m" not in log
        html = save("screen.html").read_text()
        assert "VISIBLE &lt;&amp;&gt; 中😺" in html and "\x1b[31m" not in html
        assert not save("cancel.txt", "cancel").exists()
        keep = root / "existing.txt"
        keep.write_bytes(b"KEEP")
        save("existing.txt", "decline")
        assert keep.read_bytes() == b"KEEP"
        save("existing.txt", "accept")
        assert keep.read_text() == log
        ui.xdo(
            "mousemove", "--window", ui.window, 500, 390, "click", "--repeat", 22, "4"
        )
        scroll = save("scroll.txt").read_text()
        assert "HISTORY-" in scroll and "LATER-OUTPUT" not in scroll
        ui.xdo(
            "mousemove", "--window", ui.window, 500, 390, "click", "--repeat", 35, "5"
        )
        ui.click(500, 390)
        ui.type_text(
            "wait; for i in {1..80}; do printf 'HISTORY-%s  \\n' \"$i\"; done; printf '\\033[?1049h\\033[2J\\033[H'; touch "
            + str(root / "alt1")
            + "; IFS= read -rsn1 a; printf ALT-CURRENT; touch "
            + str(root / "alt2")
            + "; IFS= read -rsn1 b; printf '\\033[?1049l'"
        )
        ui.key("Return")
        ui.wait("blank alternate screen", (root / "alt1").is_file)
        empty = save("blank.txt").read_text()
        assert not empty.strip("\n"), repr(empty)
        ui.click(500, 390)
        ui.key("x")
        ui.wait("alternate screen output", (root / "alt2").is_file)
        alt = save("alternate.txt").read_text()
        assert alt.startswith("ALT-CURRENT"), repr(alt[:70])
        ui.click(500, 390)
        ui.key("shift+Page_Up")
        preview = save("history.txt").read_text()
        assert re.search(r"HISTORY-\d+  \n", preview), repr(preview[:400])
        assert "ALT-CURRENT" not in preview
        # A short left click dismisses the keyboard preview. Reopen a distinct
        # history view using an actual X11 Shift + Button4 wheel event.
        ui.click(500, 390)
        assert save("preview-dismissed.txt").read_text().startswith("ALT-CURRENT")
        ui.xdo(
            "mousemove",
            "--window",
            ui.window,
            500,
            390,
            "keydown",
            "Shift_L",
            "click",
            4,
            "keyup",
            "Shift_L",
        )
        wheel = save("preview-wheel.txt").read_text()
        assert re.search(r"HISTORY-\d+  \n", wheel) and "ALT-CURRENT" not in wheel, (
            repr(wheel[:400])
        )
        print(
            "Saved current, selected, scrolled, alternate, empty, Shift+PageUp and physical Shift+wheel; GTK format, cancel and overwrite passed.",
            flush=True,
        )


if __name__ == "__main__":
    run_private(exercise, "screen-export-x11.py /path/to/app")
