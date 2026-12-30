"""Verify Settings clears only inactive logs while a real native PTY writes both files."""
import os
from pathlib import Path
import runpy

HERE = Path(__file__).resolve().parent
settings = runpy.run_path(str(HERE / "session-log-settings-x11.py"))
TIMESTAMP = "2026-11-28T01-02-03"
ARTIFACT = TIMESTAMP + ".TXT"
CONFIRM = "This will permanently delete all session log files in the save directory. " \
          "This cannot be undone. Continue?"


def decide(ui, accept):
    target = settings["session_logs_clear_button"](ui)
    rect = target.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)
    ui.wait("Clear all logs confirmation", lambda: next(
        (node for node in ui.elements() if node.get_name() == CONFIRM and node.get_child_count()), None))
    ui.key("Return" if accept else "Escape")
    ui.wait("confirmation dismissed", lambda: not ui.find(None, CONFIRM))


def verify(ui, directory, auto, manual, send, reads):
    outside = directory.parent / "outside-log-root"
    outside.mkdir()
    (outside / ARTIFACT).write_text("outside")
    inactive = [ARTIFACT, "prefix_" + TIMESTAMP + ".HtMl", "9999-45-67T89-90-91.log",
                "old-host/" + ARTIFACT, "old-host/" + TIMESTAMP + "-2.log",
                "mixed/" + ARTIFACT, "mixed/labeled_" + TIMESTAMP + ".html",
                str((auto.parent / ("inactive_" + TIMESTAMP + ".txt")).relative_to(directory))]
    unrelated = ["keep.txt", TIMESTAMP + ".ans", "_" + TIMESTAMP + ".txt",
                 "sub/deeper/" + ARTIFACT, "mixed/foreign", "no-delete/foreign"]
    unwritable = directory / "no-delete" / ARTIFACT
    for name in inactive + unrelated + [str(unwritable.relative_to(directory))]:
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(name)
    unreadable = directory / "unreadable"
    unreadable.mkdir()
    (directory / "empty").mkdir()
    symlinks = [directory / "linked-host", directory / ("link_" + TIMESTAMP + ".txt"),
                directory / "mixed" / ("link_" + TIMESTAMP + ".txt")]
    symlinks[0].symlink_to(outside, target_is_directory=True)
    for link in symlinks[1:]:
        link.symlink_to(outside / ARTIFACT)
    alias = directory / ("alias_" + TIMESTAMP + ".txt")
    os.link(manual, alias)
    permission_checks = os.getuid() != 0
    if permission_checks:
        unwritable.parent.chmod(0o555)
        unreadable.chmod(0)
    terminal_window = ui.window

    try:
        settings["open_settings"](ui)
        expected = "Deleted 7 file(s), 2 failed." if permission_checks else "Deleted 8 file(s), 0 failed."
        decide(ui, False)
        assert all((directory / name).is_file() for name in inactive)
        assert not ui.find(None, expected)
        decide(ui, True)
        ui.wait("cleared inactive files", lambda: not any((directory / name).exists() for name in inactive))
        ui.control(None, expected)
        assert not (directory / "old-host").exists()
        assert all((directory / name).read_text() == name for name in unrelated)
        assert unwritable.is_file() == permission_checks
        assert all(link.is_symlink() for link in symlinks)
        assert all(path.is_file() for path in (auto, manual, alias))
        assert (outside / ARTIFACT).read_text() == "outside"
        assert unreadable.is_dir() and (directory / "empty").is_dir()
        decide(ui, False)
        ui.control(None, expected)
        settings_window = ui.window
        ui.request_close()
        ui.wait("settings closed", lambda: settings_window not in settings["settings_windows"](ui))
        ui.window = terminal_window
        ui.xdo("windowfocus", "--sync", terminal_window)
        ui.control("toggle button", "Stop session log")
        send("LIVE_AFTER_LOG_CLEAR")
        ui.wait("active automatic and manual files kept writing",
                lambda: b"LIVE_AFTER_LOG_CLEAR" in reads(auto) and b"LIVE_AFTER_LOG_CLEAR" in reads(manual))
        assert reads(alias) == reads(manual)
        print(expected, "Cancelled and confirmed in the real dialog. Both live files continued writing.", flush=True)
    finally:
        if permission_checks:
            unwritable.parent.chmod(0o755)
            unreadable.chmod(0o755)
