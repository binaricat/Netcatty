"""Exercise serial window ownership or line editing on a Linux PTY pair."""
import errno
import fcntl
import json
import os
from pathlib import Path
import runpy
import subprocess
import time

from native_x11 import native_window, run_private

Device = runpy.run_path(str(Path(__file__).with_name("protocol-login-x11.py")))["Device"]


def exercise(binary, profile):
    os.environ.pop("NETCATTY_TEST_FULL_SESSION_PEER", None)
    dev = Device("serial", "peer", {})
    scenario = os.environ.get("NETCATTY_SERIAL_INPUT")
    line_mode = scenario == "line"
    char_mode = scenario == "char"
    copy_char = scenario == "copy-char"
    backspace_source = os.environ.get("NETCATTY_SERIAL_BACKSPACE_SOURCE", "device")
    charset = os.environ.get("NETCATTY_SERIAL_CHARSET", "utf-8")
    glyph = "中".encode(charset)
    editable = os.environ.get("NETCATTY_SERIAL_SNIPPET_TAIL") == "1"
    history = os.environ.get("NETCATTY_SERIAL_HISTORY_TAIL") == "1"
    group_configs = []
    snippets = []
    if scenario:
        dev.host["serialConfig"].update(lineMode=line_mode, localEcho=True)
    if char_mode or copy_char:
        dev.host["charset"] = charset
        dev.host["serialConfig"].update(byteOrientedBackspace=True, backspaceBehavior="ctrl-h")
        if backspace_source != "device":
            dev.host["group"] = "Lab/Board"
            group_configs = [{"path": "Lab", "backspaceBehavior": "ctrl-h"}]
            if backspace_source == "group":
                del dev.host["serialConfig"]["backspaceBehavior"]
            else:
                assert backspace_source == "legacy-default"
                dev.host["serialConfig"]["backspaceBehavior"] = "default"
        if editable:
            snippets = [{"id": "tail", "label": "Editable CJK", "shortkey": "Ctrl + Shift + F9",
                         "command": "中", "noAutoRun": True}]
    try:
        (profile / "vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{
            "hosts":[dev.host],"keys":[],"snippets":snippets,"groupConfigs":group_configs,"syncedAt":0},
            "shellHistory": [{"id":"row", "hostId":"local-shell", "hostLabel":"Bash",
                              "sessionId":"local-shell", "timestamp":1800000000000, "command":"中"}] if history else []}))
        (profile / "settings.json").write_text(json.dumps({"settings":{
            "terminalSettings":{"startupCommandDelayMs":0,"confirmBeforeMultilinePaste":line_mode},
            "systemPrefs":{"closeToTray":False}}}))
        with native_window(binary) as ui:
            def focus(window):
                ui.window = window
                ui.xdo("windowraise", window, "windowfocus", "--sync", window)

            def line(marker):
                start = len(dev.received)
                ui.click(430, 320)
                ui.type_text(marker)
                ui.key("Return")
                ui.wait("serial PTY received " + marker,
                        lambda: marker.encode() + b"\r" in dev.received[start:])

            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(dev.label)
            ui.wait("saved serial query",lambda: ui.atspi.Text.get_text(search,0,-1)==dev.label)
            time.sleep(.2)
            ui.key("Return")
            ui.wait("source startup reached serial device",lambda: dev.command in dev.received)
            if line_mode or char_mode:
                ui.click(430,320)
                time.sleep(.25)
                if history:
                    lab = runpy.run_path(str(Path(__file__).with_name("snippet-telnet-login-x11.py")))
                    start = len(dev.received)
                    lab["exercise_input"](ui, None, "history-paste-detail", history_opener=None)
                    ui.wait("History draft sent", lambda: bytes(dev.received[start:]) == glyph)
                    ui.key("BackSpace")
                    ui.key("Return")
                    expected = glyph + b"\x08" * len(glyph) + b"\r"
                    ui.wait("History draft erased by wire width", lambda: bytes(dev.received[start:]) == expected)
                    print("editable History draft", expected.hex(), flush=True)
                    return
                if editable:
                    results = []
                    for uncertain in (False, True):
                        start = len(dev.received)
                        ui.key("ctrl+shift+F9")
                        ui.wait("editable snippet sent", lambda: bytes(dev.received[start:]).count(glyph) == 1)
                        if uncertain:
                            ui.key("Left")
                            ui.key("ctrl+shift+F9")
                            ui.wait("second editable snippet", lambda: bytes(dev.received[start:]).count(glyph) == 2)
                        ui.key("BackSpace")
                        ui.key("Return")
                        ui.wait("editable command submitted", lambda: bytes(dev.received[start:]).endswith(b"\r"))
                        results.append(bytes(dev.received[start:]))
                    assert results[0].endswith(b"\x08" * len(glyph) + b"\r")
                    assert results[1].endswith(glyph + b"\x08\r")
                    print("editable CJK snippet known and moved cursor", [item.hex() for item in results], flush=True)
                    return
                start=len(dev.received)
                ui.type_text("ab")
                ui.key("BackSpace")
                ui.type_text("c")
                time.sleep(.2)
                typed=bytes(dev.received[start:])
                ui.key("Return")
                time.sleep(.25)
                ui.wait("complete Enter wire",lambda:bytes(dev.received[start:]).endswith(b"\r"))
                submitted=bytes(dev.received[start:])
                start=len(dev.received)
                ui.type_text("erase")
                ui.key("ctrl+u")
                ui.type_text("new")
                ui.key("Return")
                time.sleep(.25)
                cleared=bytes(dev.received[start:])
                start=len(dev.received)
                ui.type_text("discard")
                ui.key("ctrl+c")
                ui.type_text("fresh")
                ui.key("Return")
                time.sleep(.25)
                interrupted=bytes(dev.received[start:])
                start=len(dev.received)
                subprocess.run(["xclip","-selection","clipboard","-i"],input="中",text=True,
                               stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
                ui.key("ctrl+shift+v")
                ui.key("BackSpace")
                ui.key("Return")
                time.sleep(.25)
                wide=bytes(dev.received[start:])
                print(scenario, "wire hex before Enter / after Enter / Ctrl+U / Ctrl+C / CJK",
                      [value.hex() or "(empty)" for value in (typed, submitted, cleared, interrupted, wide)], flush=True)
                if line_mode:
                    assert (typed, submitted, cleared, interrupted, wide) == (b"", b"ac\r", b"new\r", b"\x03fresh\r", b"\r")
                else:
                    bs = b"\x7f" if backspace_source == "legacy-default" else b"\x08"
                    assert (typed, submitted, cleared, interrupted, wide) == (
                        b"ab" + bs + b"c", b"ab" + bs + b"c\r", b"erase\x15new\r", b"discard\x03fresh\r",
                        glyph + bs * len(glyph) + b"\r")

                def paste(text, button):
                    subprocess.run(["xclip", "-selection", "clipboard", "-i"], input=text, text=True,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
                    ui.key("ctrl+shift+v")
                    paced = ui.control("button", "Send line by line")
                    bounds = paced.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    # The primary action sits 8 px after the accessible paced action.
                    x = bounds.x + bounds.width + 20 if button == "Send" else bounds.x + bounds.width // 2
                    ui.click(x, bounds.y + bounds.height // 2)
                    ui.wait("confirmation dismissed", lambda: not ui.find("button", "Send line by line"))

                if line_mode:
                    start = len(dev.received)
                    paste("first\nsecond\ntail", "Send")
                    ui.wait("two submitted clipboard lines", lambda: bytes(dev.received[start:]) == b"first\rsecond\r")
                    ui.key("Return")
                    ui.wait("clipboard draft submitted", lambda: bytes(dev.received[start:]) == b"first\rsecond\rtail\r")
                    start = len(dev.received)
                    ui.type_text("prefix")
                    paste("one\ntwo", "Send line by line")
                    ui.wait("paced clipboard lines", lambda: bytes(dev.received[start:]) == b"prefixone\rtwo\r")
                    print("Clipboard normal send retained a draft and paced send committed both lines", flush=True)

                if os.environ.get("NETCATTY_SERIAL_ECHO") == "1":
                    dev.send(b"\x1b[2J\x1b[HECHO:")
                    time.sleep(.2)
                    ui.type_text("ab");ui.key("BackSpace");ui.type_text("c");ui.key("Return")
                    ui.type_text("Z");ui.key("ctrl+c");ui.type_text("T")
                    time.sleep(.2)
                    dev.send(b"|END")
                    time.sleep(.2)
                    ui.open_menu(430,320,"Select All");ui.click_control("menu item","Select All")
                    ui.open_menu(430,320,"Copy");ui.click_control("menu item","Copy")
                    time.sleep(.25)
                    contents=subprocess.check_output(["xclip","-selection","clipboard","-o"],text=True,timeout=3)
                    print("selected terminal text",repr(contents[-380:]),flush=True)
                    wanted="ECHO:ac\nZT|END"
                    assert wanted in contents, (wanted,contents)
                return
            line("SOURCE_BEFORE_COPY")
            main = ui.window
            ui.open_menu(152,22,"Copy Tab to New Window")
            ui.click_control("menu item","Copy Tab to New Window")

            def peer_id():
                windows=ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").split()
                return next((wid for wid in windows if wid!=main),None)
            peer=ui.wait("copied window",peer_id)
            focus(peer)
            assert "WIDTH=1400" in ui.xdo("getwindowgeometry","--shell",peer).splitlines()
            ui.control("button", "Show logs")
            with open(dev.host["serialConfig"]["path"], "rb", buffering=0) as probe:
                try:
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError as error:
                    assert error.errno in (errno.EAGAIN, errno.EWOULDBLOCK), error
                else:
                    raise AssertionError("the active serial device allowed a second exclusive lock")
            assert dev.received.count(dev.command) == 1
            focus(main)
            line("SOURCE_AFTER_COPY")
            ui.request_close()
            ui.wait("source window closed, copied tab remains", lambda: ui.find_window() == peer)
            focus(peer)
            ui.open_menu(152,22,"Reconnect")
            ui.click_control("menu item","Reconnect")
            ui.wait("copied session now owns original device",lambda: dev.received.count(dev.command)==2)
            if copy_char:
                start = len(dev.received)
                ui.click(430, 320)
                subprocess.run(["xclip", "-selection", "clipboard", "-i"], input="中", text=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
                ui.key("ctrl+shift+v")
                ui.key("BackSpace")
                ui.key("Return")
                expected = glyph + b"\x08" * len(glyph) + b"\r"
                ui.wait("copied session still uses the configured charset and backspace",
                        lambda: bytes(dev.received[start:]) == expected)
                print("copied serial session charset and backspace", expected.hex(), flush=True)
            line("PEER_AFTER_RECONNECT")
            ui.request_close()
            assert ui.process.wait(timeout=15) == 0
            print("Second window reported busy while the source owned the PTY; source retained input, "
                  "closing it released the slave and reconnect in the peer ran startup exactly once.", flush=True)
    finally:
        dev.close()


if __name__ == "__main__":
    run_private(exercise, "peer-serial-x11.py PATH_TO_BINARY")
