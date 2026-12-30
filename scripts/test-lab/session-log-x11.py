"""Use the GPUI terminal, stock desktop Save File, and actual PTY log files."""
from contextlib import contextmanager, nullcontext
import json
import os
from pathlib import Path
import re
import runpy
import shlex
import subprocess

from native_x11 import native_window, run_private

HERE = Path(__file__).resolve().parent
desktop = runpy.run_path(str(HERE / "note-export-x11.py"))
gtk = runpy.run_path(str(HERE / "note-export-chooser.py"))
ssh = runpy.run_path(str(HERE / "remote-copy-x11.py"))
telnet = runpy.run_path(str(HERE / "remote-copy-telnet-x11.py"))
Device = runpy.run_path(str(HERE / "protocol-login-x11.py"))["Device"]
PHASES = ("BEFORE_HAND_RECORD", "DURING_HAND_RECORD", "AFTER_HAND_RECORD")


@contextmanager
def serial_device():
    device = Device("serial", "live-log", {})
    try:
        yield device
    finally:
        device.close()


def exercise(binary, profile):
    output_dir = profile / "automatic logs"
    manual_dir = profile / "manual logs"
    marks = profile / "program markers"
    for directory in (output_dir, manual_dir, marks):
        directory.mkdir()
    file_format = os.environ.get("NETCATTY_TEST_LOG_FORMAT", "txt")
    extension = "log" if file_format == "raw" else file_format
    protocol = os.environ.get("NETCATTY_TEST_LOG_PROTOCOL", "local")
    reconnect = os.environ.get("NETCATTY_TEST_LOG_RECONNECT") == "1"
    open_with = os.environ.get("NETCATTY_TEST_LOG_OPEN") == "1"
    close_window = os.environ.get("NETCATTY_TEST_LOG_CLOSE") == "1"
    clear = os.environ.get("NETCATTY_TEST_LOG_CLEAR") == "1"
    assert protocol in ("local", "ssh", "telnet", "serial")
    assert not reconnect or protocol == "local"
    assert not (close_window or clear) or protocol == "local"
    launches = marks / "launches"
    telnet_streams = []
    telnet_inputs = {phase: f"nct-log-{index}".encode() for index, phase in enumerate(PHASES)}
    if protocol == "ssh":
        transport = ssh["openssh"]()
    elif protocol == "telnet":
        responses = {token: f"\033[31m{phase}\033[0m 中文\r\n$ ".encode("gb18030")
                     for phase, token in telnet_inputs.items()}
        transport = telnet["service"](telnet_streams, responses=responses)
    elif protocol == "serial":
        transport = serial_device()
    else:
        transport = nullcontext(None)
    with transport as remote:
        label = "Live log fixture"
        host = {"id": "live-log", "label": label, "hostname": "localhost", "protocol": "local",
                "os": "linux", "tags": [], "localShell": "/bin/bash",
                "localShellArgs": ["--noprofile", "--norc"], "localStartDir": str(profile)}
        if reconnect:
            host["startupCommand"] = "printf '%s\\n' \"$$\" >> " + shlex.quote(str(launches))
        if protocol == "ssh":
            container, port, _, password = remote
            host.update(hostname="127.0.0.1", protocol="ssh", port=port, username="nctclone",
                        password=password, authMethod="password", charset="GBK")
        elif protocol == "telnet":
            port, _ = remote
            host.update(hostname="127.0.0.1", protocol="telnet", port=port, telnetPort=port, charset="gb18030")
        elif protocol == "serial":
            host.update(protocol="serial", serialConfig=remote.host["serialConfig"], charset="CP936")
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0,
        }}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "systemPrefs": {"sessionLogsEnabled": True, "sessionLogsDir": str(output_dir),
                            "sessionLogsFormat": file_format, "sessionLogsTimestamps": True, "closeToTray": False},
            "terminalSettings": {"verifyHostKeys": False},
        }}))

        with desktop["desktop_portal"](), native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            entry = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(label)
            ui.wait("saved terminal selected", lambda: ui.atspi.Text.get_text(entry, 0, -1) == label)
            ui.key("Return")
            ui.control("frame", label)
            ui.control("toggle button", "Start session log")
            if protocol == "local":
                ui.wait("actual Bash PTY", ui.pty_masters)
            elif protocol == "telnet":
                ui.wait("actual Telnet socket connected", lambda: len(telnet_streams) == 1)

            def reads(path):
                return path.read_bytes() if path.is_file() else b""

            def send(label):
                if protocol == "telnet":
                    token = telnet_inputs[label]
                    ui.click(650, 390)
                    ui.type_text(token.decode())
                    ui.key("Return")
                    ui.wait("real Telnet server received input", lambda: token in telnet_streams[0])
                    return
                if protocol == "serial":
                    remote.send(f"\033[31m{label}\033[0m 中文\r\n$ ".encode("gb18030"))
                    return
                mark = marks / label
                target = f"/tmp/{label}.marker" if protocol == "ssh" else str(mark)
                ui.click(650, 390)
                suffix = r" \326\320\316\304" if protocol == "ssh" else ""
                command = f"printf '\\033[31m%s\\033[0m{suffix}\\n' {label} | tee {shlex.quote(target)}"
                ui.type_text(command)
                ui.key("Return")

                def contents():
                    if protocol == "ssh":
                        return subprocess.check_output(["docker", "exec", container, "sh", "-c",
                                                        'test -f "$1" && cat "$1" || true', "sh", target])
                    return reads(mark)

                ui.wait("real program output " + label, lambda: label.encode() in contents())

            def suggested():
                picker = gtk["gtk_title"]("Save File")
                if picker:
                    for node in gtk["nodes"](picker):
                        if node.get_text_iface() and gtk["showing"](node):
                            value = ui.atspi.Text.get_text(node, 0, -1)
                            if re.fullmatch(r".+_\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}\." + extension, value):
                                return value

            def choose(destination=None, decision="save"):
                ui.click_control("toggle button", "Start session log")
                source = ui.wait("real chooser starts with named log", suggested)
                desktop["save"](ui, source, destination, decision)

            planned = (output_dir / ("manual_2026-10-21T01-02-03." + extension) if clear
                       else manual_dir / ("manual session." + extension))
            planned.write_bytes(b"KEEP")
            choose(planned, "decline")
            assert planned.read_bytes() == b"KEEP"
            ui.control("toggle button", "Start session log")
            send("BEFORE_HAND_RECORD")
            auto_path = ui.wait("automatic log from the real connection", lambda: next(
                (file for file in output_dir.rglob("*." + extension)
                 if b"BEFORE_HAND_RECORD" in reads(file)), None))
            assert len(auto_path.relative_to(output_dir).parts) == 2
            expected_directory = {"ssh": label, "local": "Local", "telnet": "127.0.0.1"}
            if protocol == "serial":
                expected_directory["serial"] = remote.host["serialConfig"]["path"].replace("/", "_")
            assert auto_path.parent.name == expected_directory[protocol], auto_path
            choose(planned, "accept")
            ui.control("toggle button", "Stop session log")
            send("DURING_HAND_RECORD")
            ui.wait("manual log flushed without stopping", lambda: b"DURING_HAND_RECORD" in reads(planned))
            if clear:
                clear_fixture = runpy.run_path(str(HERE / "session-log-clear-x11.py"))
                clear_fixture["verify"](ui, output_dir, auto_path, planned, send, reads)
            if reconnect:
                pids = lambda: reads(launches).splitlines()
                first_pid = ui.wait("initial real Bash PID", lambda: len(pids()) == 1 and int(pids()[0]))
                ui.click(650, 390)
                ui.type_text("exit 7")
                ui.key("Return")
                ui.wait("first Bash child exited", lambda: not Path(f"/proc/{first_pid}").exists())
                ui.control("toggle button", "Stop session log")
                tab = ui.control("page tab", label)
                bounds = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.open_menu(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2, "Reconnect")
                ui.click_control("menu item", "Reconnect")
                ui.wait("a different Bash child started", lambda: len(pids()) == 2 and int(pids()[1]) != first_pid)
                ui.control("toggle button", "Stop session log")
                send("AFTER_RECONNECT")
                ui.wait("same manual file captured the reconnect", lambda: b"AFTER_RECONNECT" in reads(planned))
                previous_auto_path, auto_path = auto_path, ui.wait("new automatic file followed the new PTY", lambda: next(
                    (file for file in output_dir.rglob("*." + extension)
                     if file != auto_path and b"AFTER_RECONNECT" in reads(file)), None))
                assert b"DURING_HAND_RECORD" in reads(previous_auto_path)
                assert b"AFTER_RECONNECT" not in reads(previous_auto_path)
            ui.click_control("toggle button", "Stop session log")
            ui.control("toggle button", "Start session log")
            send("AFTER_HAND_RECORD")
            ui.wait("automatic log kept recording", lambda: b"AFTER_HAND_RECORD" in reads(auto_path))

            manual, auto = reads(planned), reads(auto_path)
            assert b"DURING_HAND_RECORD" in manual
            assert b"BEFORE_HAND_RECORD" not in manual and b"AFTER_HAND_RECORD" not in manual
            assert b"AFTER_HAND_RECORD" in auto
            if reconnect:
                assert b"AFTER_RECONNECT" in manual and b"AFTER_RECONNECT" in auto
                assert b"BEFORE_HAND_RECORD" not in auto and b"DURING_HAND_RECORD" not in auto
            else:
                assert b"BEFORE_HAND_RECORD" in auto and b"DURING_HAND_RECORD" in auto
            if file_format == "raw":
                assert b"\033[31mDURING_HAND_RECORD\033[0m" in manual
            else:
                assert b"\033[31m" not in manual
                if file_format == "html":
                    assert b"<html" in manual and b"DURING_HAND_RECORD" in manual
            if protocol in ("ssh", "telnet", "serial"):
                assert "中文".encode() in manual and "中文".encode() in auto
                ui.open_menu(650, 390, "Select All")
                ui.click_control("menu item", "Select All")
                ui.key("ctrl+shift+c")

                def clipboard():
                    return subprocess.run(["xclip", "-selection", "clipboard", "-o"],
                                          capture_output=True, timeout=3).stdout

                ui.wait("terminal grid and log show the same decoded CJK", lambda: "中文".encode() in clipboard())
            if protocol == "telnet":
                def input_chinese():
                    ui.click(650, 390)
                    subprocess.run(["xclip", "-selection", "clipboard", "-i"],
                                   input="输入".encode(), stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, check=True)
                    ui.key("ctrl+shift+v")
                    ui.key("Return")

                input_chinese()
                ui.wait("actual Telnet wire uses the saved host encoding",
                        lambda: "输入".encode("gb18030") in telnet_streams[0])
                ui.click_control("button", "More actions")
                ui.click_control("menu item", "Encoding")
                ui.click_control("menu item", "UTF-8")
                input_chinese()
                ui.wait("actual Telnet wire uses the new toolbar encoding",
                        lambda: "输入".encode() in telnet_streams[0])
            if open_with:
                opened = marks / "opened-log"
                program = profile / "Log viewer fixture"
                program.write_text("#!/bin/sh\nprintf '%s' \"$1\" > " + shlex.quote(str(opened)) + "\n")
                program.chmod(0o700)

                def log_menu(choice):
                    ui.click_control("button", "More actions")
                    ui.click_control("menu item", "Session log")
                    ui.click_control("menu item", choice)

                log_menu("Open with…")
                application_picker = ui.wait("real application chooser", lambda:
                    desktop["picker_id"]("Select Application") or desktop["picker_id"]("Open File"))
                ui.xdo("windowfocus", "--sync", application_picker)
                ui.xdo("key", "ctrl+l")
                ui.xdo("type", "--", str(program))
                ui.xdo("key", "Return")
                ui.wait("actual app opened the stopped manual log", lambda: reads(opened) == os.fsencode(planned))
                opened.unlink()
                preferences = json.loads((profile / "settings.json").read_text())["localUi"]
                assert preferences["netcatty.sessionLogApplication"]["path"] == str(program)
                ui.xdo("windowfocus", "--sync", ui.window)
                log_menu("Open")
                ui.wait("saved application opened the same log", lambda: reads(opened) == os.fsencode(planned))
                print("Open with and Open launched the actual saved file with the chosen application.", flush=True)
            if close_window:
                final_log = manual_dir / ("close window." + extension)
                choose(final_log)
                ui.control("toggle button", "Stop session log")
                send("BEFORE_WINDOW_CLOSE")
                ui.request_close()
                assert ui.process.wait(timeout=12) == 0
                assert all(b"\033[31mBEFORE_WINDOW_CLOSE\033[0m" in reads(path)
                           if file_format == "raw" else b"BEFORE_WINDOW_CLOSE" in reads(path)
                           for path in (final_log, auto_path))
                print("Normal window close finalized both live files.", flush=True)
            print(protocol, file_format, "declined and accepted overwrite, live manual write, manual stop, automatic disk output.",
                  auto_path.relative_to(output_dir), flush=True)


if __name__ == "__main__":
    run_private(exercise, "session-log-x11.py PATH_TO_BINARY")
