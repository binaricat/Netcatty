#!/usr/bin/env python3
"""Verify native saved Telnet and serial login/startup in a private Linux GPUI window.
Uses actual loopback TCP and PTY master/slave pairs; no physical serial device.
Usage: python3 scripts/test-lab/protocol-login-x11.py target/debug/netcatty-gpui
"""
import contextlib
import json
import os
import pty
from pathlib import Path
import select
import socket
import threading
import time
import tty

from native_x11 import native_window, run_private


class Device:
    def __init__(self, protocol, name, credentials, listener=None):
        self.protocol = protocol
        self.label = protocol + "-" + name
        self.command = ("RUN_" + self.label).encode()
        self.received = bytearray()
        self.times = []
        self.ready = threading.Event()
        self.closed = threading.Event()
        self.sock = None
        self.host = {"id": self.label, "label": self.label, "hostname": "127.0.0.1",
                     "os": "linux", "tags": [], "protocol": protocol, "username": "",
                     "startupCommand": self.command.decode(), **credentials}
        if protocol == "serial":
            self.master, self.slave = pty.openpty()
            tty.setraw(self.slave)
            self.host["serialConfig"] = {"path": os.ttyname(self.slave), "baudRate": 115200}
            self.ready.set()
        else:
            self.listener = listener or socket.create_server(("127.0.0.1", 0))
            self.listener.settimeout(.1)
            self.host["telnetPort"] = self.listener.getsockname()[1]
        self.worker = threading.Thread(target=self.receive, daemon=True)
        self.worker.start()

    def receive(self):
        try:
            if self.protocol == "telnet":
                while not self.closed.is_set():
                    try:
                        self.sock, _ = self.listener.accept()
                        break
                    except TimeoutError:
                        pass
                if self.sock is None:
                    return
                self.sock.sendall(bytes([255, 251, 1]))  # IAC WILL ECHO
                self.ready.set()
            fd = self.sock if self.sock else self.master
            while not self.closed.is_set():
                if not select.select([fd], [], [], .1)[0]:
                    continue
                chunk = self.sock.recv(65536) if self.sock else os.read(fd, 65536)
                if not chunk:
                    break
                self.received.extend(chunk)
                self.times.append((time.monotonic(), len(self.received)))
        except ConnectionResetError:
            return
        except (OSError, ValueError):
            if not self.closed.is_set():
                raise

    def send(self, data):
        assert self.ready.wait(5)
        if self.sock:
            self.sock.sendall(data)
        else:
            os.write(self.master, data)

    def close(self):
        self.closed.set()
        if self.protocol == "telnet":
            self.listener.close()
            if self.sock:
                self.sock.close()
        else:
            os.close(self.master)
            os.close(self.slave)
        self.worker.join(1)


def exercise(binary, profile):
    devices = {}
    credentials = {"username":"lab-user", "password":"lab-value"}
    with contextlib.ExitStack() as cleanup:
        for protocol in ("telnet", "serial"):
            for case, creds in (("quiet", credentials), ("success", credentials), ("manual", credentials),
                                ("incomplete", {"username":"lab-user"}), ("empty", {"password":""}),
                                ("unconfigured", {}), ("delay", credentials), ("entered", credentials)):
                device = Device(protocol, case, creds)
                cleanup.callback(device.close)
                devices[protocol, case] = device
        for protocol, case in (("telnet", "restart"), ("serial", "restart"), ("serial", "rejected"), ("serial", "expired")):
            device = Device(protocol, case, credentials)
            cleanup.callback(device.close)
            devices[protocol, case] = device
        snippet_login = os.environ.get("NETCATTY_SERIAL_SNIPPET_LOGIN") == "1"
        line_takeover = os.environ.get("NETCATTY_SERIAL_LINE_TAKEOVER") == "1"
        if line_takeover:
            devices["serial", "manual"].host["serialConfig"]["lineMode"] = True
        snippets = [
            {"id": mode, "label": mode, "command": "first\nsecond", "multiLineRunMode": mode, "shortkey": chord}
            for mode, chord in (("paste", "Ctrl + Shift + F9"), ("lineDelay", "Ctrl + Shift + F10"))
        ] if snippet_login else []
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1, "payload":{
            "hosts":[d.host for d in devices.values()], "keys":[], "snippets":snippets, "syncedAt":0}}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"terminalSettings":{"startupCommandDelayMs":400}}}))
        with native_window(binary) as ui:
            ui.control("frame","Vaults")

            def open_device(protocol, case):
                device = devices[protocol, case]
                ui.key("ctrl+j")
                search = ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(device.label)
                ui.wait(device.label,lambda: ui.atspi.Text.get_text(search,0,-1)==device.label)
                ui.key("Return")
                ui.wait(device.label+" selected", lambda: not ui.find("entry","Search hosts, open tabs, ssh user@host:port, or commands..."))
                assert device.ready.wait(6), device.label
                if protocol == "serial":
                    def serial_attached():
                        for descriptor in Path(f"/proc/{ui.process.pid}/fd").iterdir():
                            try:
                                if os.readlink(descriptor) == device.host["serialConfig"]["path"]:
                                    return True
                            except FileNotFoundError:
                                continue
                    ui.wait(device.label+" opened by GPUI", serial_attached)
                time.sleep(.15)
                return device

            def see(device, expected, start=0):
                ui.wait(device.label+" wire "+repr(expected),lambda: expected in device.received[start:])
            def prompt(device, text, expected):
                start = len(device.received)
                device.send(b"\r\n"+text)
                see(device, expected, start)
            def key(keysym):
                ui.click(600,400)
                ui.key(keysym)
            def no_command(device):
                assert device.command not in device.received, (device.label, bytes(device.received))

            if line_takeover:
                device = open_device("serial", "manual")
                ui.click(450, 350)
                ui.type_text("draft")
                device.send(b"\r\nUsername: ")
                time.sleep(1.8)
                assert not device.received, bytes(device.received)
                ui.key("Return")
                see(device, b"draft\r")
                assert bytes(device.received) == b"draft\r"
                print("Serial buffered takeover cancelled auto-login before any wire data; Enter sent only the draft", flush=True)
                return

            if snippet_login:
                results = {}
                for mode, case in (("control", "quiet"), ("paste", "success"), ("lineDelay", "restart"),
                                   ("compose", "entered"), ("manual", "manual")):
                    device = open_device("serial", case)
                    if mode in ("paste", "lineDelay"):
                        key("ctrl+shift+F9" if mode == "paste" else "ctrl+shift+F10")
                        see(device, b"second")
                    elif mode == "compose":
                        ui.click_control("toggle button", "Compose Bar")
                        field = ui.wait("Compose editor", lambda: next((n for n in ui.elements()
                            if n.get_role_name() in ("text", "entry")
                            and n.get_state_set().contains(ui.atspi.StateType.EDITABLE)), None))
                        rect = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                        ui.click(rect.x + rect.width // 2, rect.y + rect.height // 2)
                        ui.type_text("compose-proof")
                        ui.key("Return")
                        see(device, b"compose-proof")
                    elif mode == "manual":
                        ui.click(450, 350)
                        ui.type_text("manual")
                        see(device, b"manual")
                    device.send(b"\r\nUsername: ")
                    deadline = time.monotonic() + 1.8
                    while b"lab-user\r" not in device.received and time.monotonic() < deadline:
                        time.sleep(.04)
                    if b"lab-user\r" in device.received:
                        device.send(b"\r\nPassword: ")
                        see(device, b"lab-value\r")
                    before = {"control": b"", "paste": b"first\nsecond\r", "lineDelay": b"first\rsecond\r",
                              "compose": b"compose-proof\r", "manual": b"manual"}[mode]
                    expected = before if mode == "manual" else before + b"lab-user\rlab-value\r"
                    wire = bytes(device.received)
                    print(mode, device.host["serialConfig"]["path"], repr(wire), flush=True)
                    results[mode] = wire == expected
                assert all(results.values()), results
                return

            # Reuse the same saved tab. The first attempt is sitting at its
            # password prompt while the replacement accepts an independent TCP socket.
            previous = open_device("telnet", "restart")
            prompt(previous, b"login:", b"lab-user\r")
            current = Device("telnet", "restart", credentials, previous.listener.dup())
            cleanup.callback(current.close)
            ui.open_menu(153, 22, "Reconnect")
            ui.click_control("menu item", "Reconnect")
            assert current.ready.wait(6), "replacement socket"
            current.send(b"\r\nlab> ")
            time.sleep(.7)
            no_command(previous)
            no_command(current)
            prompt(current, b"login:", b"lab-user\r")
            prompt(current, b"Password:", b"lab-value\r")
            prompt(current, b"lab> ", current.command)
            no_command(previous)
            print("Same tab reconnected on a fresh TCP socket; only new login released its command", flush=True)

            serial = open_device("serial", "restart")
            prompt(serial, b"login:", b"lab-user\r")
            ui.open_menu(280, 22, "Reconnect")
            ui.click_control("menu item", "Reconnect")
            time.sleep(.5)
            serial.send(b"\r\nlab> ")
            time.sleep(.7)
            no_command(serial)
            prompt(serial, b"login:", b"lab-user\r")
            prompt(serial, b"Password:", b"lab-value\r")
            prompt(serial, b"lab> ", serial.command)
            assert serial.received.count(serial.command) == 1
            ui.click(600, 400)
            ui.type_text("typed-after-reconnect")
            ui.key("Return")
            see(serial, b"typed-after-reconnect\r")
            assert serial.received.count(b"typed-after-reconnect\r") == 1
            print("Same tab reopened its serial PTY; fresh login released one command", flush=True)

            quiet_serial = open_device("serial","quiet")
            began = time.monotonic()
            quiet_telnet = open_device("telnet","quiet")
            rejected = open_device("serial", "rejected")
            prompt(rejected, b"login:", b"lab-user\r")
            prompt(rejected, b"Password:", b"lab-value\r")
            rejected.send(b"\r\nLogin incorrect\r\nlogin:")
            expired = open_device("serial", "expired")
            expired_at = time.monotonic()
            late_prompt = threading.Timer(60.8, expired.send, (b"\r\nPassword:",))
            late_prompt.start()
            cleanup.callback(late_prompt.cancel)
            suppressed = [quiet_telnet, rejected, expired]
            for protocol in ("telnet","serial"):
                device = open_device(protocol,"success")
                key("Return")
                see(device,b"\r")
                prompt(device,b"Press RETURN to continue",b"\r")
                prompt(device,b"login:",b"lab-user\r")
                prompt(device,b"Password:",b"lab-value\r")
                no_command(device)
                prompt(device,b"lab> ",device.command+b"\r")
                assert device.received.count(device.command)==1

                manual = open_device(protocol,"manual")
                key("x")
                see(manual,b"x")
                manual.send(b"\r\nlogin:")
                time.sleep(.2)
                assert b"lab-user" not in manual.received
                suppressed.append(manual)

                entered = open_device(protocol, "entered")
                prompt(entered, b"login:", b"lab-user\r")
                before_enter = len(entered.received)
                key("Return")
                see(entered, b"\r", before_enter)
                entered.send(b"\r\nPassword:\r\nlab> ")
                suppressed.append(entered)

                partial = open_device(protocol,"incomplete")
                prompt(partial,b"login:",b"lab-user\r")
                partial.send(b"\r\nPassword:")
                time.sleep(.15)
                no_command(partial)
                partial.send(b"\r\nlab> ")
                if protocol=="telnet":
                    see(partial,partial.command)
                else:
                    suppressed.append(partial)

                empty = open_device(protocol,"empty")
                prompt(empty,b"login:",b"\r")
                prompt(empty,b"Password:",b"\r")
                prompt(empty,b"lab> ",empty.command)

                direct = open_device(protocol,"unconfigured")
                if protocol=="serial":
                    see(direct,direct.command)
                else:
                    direct.send(b"\r\nlab> ")
                    suppressed.append(direct)

                late = open_device(protocol,"delay")
                prompt(late,b"login:",b"lab-user\r")
                prompt(late,b"Password:",b"lab-value\r")
                late.send(b"\r\nlab> ")
                time.sleep(.08)
                key("x")
                see(late,b"x")
                suppressed.append(late)
                print(protocol,"actual wire login, wake, optional credentials and takeover passed",flush=True)
            time.sleep(max(0, began+61-time.monotonic()))
            see(quiet_serial,quiet_serial.command)
            offset = quiet_serial.received.index(quiet_serial.command)+len(quiet_serial.command)
            duration = next(t for t,n in quiet_serial.times if n>=offset)-began
            assert 63 < duration < 69, duration
            time.sleep(max(0, expired_at+67-time.monotonic()))
            late_prompt.join()
            assert b"lab-value" not in expired.received
            for device in suppressed:
                no_command(device)
            for protocol in ("telnet", "serial"):
                assert b"lab-value" not in devices[protocol, "entered"].received
            print("Serial PTY fallback in %.2fs; quiet Telnet stayed silent"%duration,flush=True)


if __name__=="__main__":
    run_private(exercise,__doc__)
