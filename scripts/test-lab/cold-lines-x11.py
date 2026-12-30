"""Compare restored Telnet TCP and serial PTY endpoints on a private Linux display."""
from contextlib import contextmanager, ExitStack
import base64
import fcntl
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import pty
import struct
import subprocess
import sys
import tempfile
import threading
import time
import tty

from native_x11 import native_window, run_private


@contextmanager
def endpoints(root, *, official_baud_fields=False):
    spec = importlib.util.spec_from_file_location("telnet_lab", Path(__file__).with_name("remote-copy-telnet-x11.py"))
    telnet = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(telnet)
    with ExitStack() as cleanup:
        port, sockets = cleanup.enter_context(telnet.service([], query_cursor=True))
        hosts = [{"id": "telnet", "label": "Terminal line", "hostname": "127.0.0.1", "protocol": "telnet",
                  "telnetPort": port, "port": port, "username": "", "os": "linux", "tags": []}]
        slaves = []
        finished = threading.Event()
        def read_port(fd, path):
            import select
            with path.open("wb", buffering=0) as output:
                while not finished.is_set():
                    if select.select([fd], [], [], .15)[0]:
                        chunk = os.read(fd, 8192)
                        output.write(chunk)
        for sid in ("serial", "omitted"):
            master, slave = pty.openpty()
            cleanup.callback(os.close, master)
            cleanup.callback(os.close, slave)
            slaves.append(slave)
            tty.setraw(slave)
            path = os.ttyname(slave)
            baud = 115200 if official_baud_fields and sid == "serial" else 19200
            host = {"id": sid, "label": sid, "protocol": "serial", "hostname": path,
                    "username": "", "os": "linux", "tags": []}
            if official_baud_fields:
                host["port"] = baud
            if not official_baud_fields or sid == "serial":
                host["serialConfig"] = {"path": path, "baudRate": baud, "dataBits": 8,
                                        "stopBits": 1, "parity": "none", "flowControl": "none"}
            hosts.append(host)
            reader = threading.Thread(target=read_port, args=(master, root/sid), daemon=True)
            reader.start()
            cleanup.callback(reader.join, 1)
        cleanup.callback(finished.set)
        yield hosts, slaves, sockets


def port_speeds(fd):
    # Linux serial drivers can select BOTHER and store the actual numeric speeds in
    # termios2. Python's tcgetattr only exposes the BOTHER selector in that case.
    info = fcntl.ioctl(fd, 0x802C542A, bytes(44))  # TCGETS2, Linux x86_64
    return struct.unpack_from("=II", info, 36)


def check_port_lock(slave, in_use):
    # A separate file description must respect the same advisory lock as
    # Electron's serial binding. A closed window leaves the device available.
    port = os.open(os.ttyname(slave), os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
    try:
        try:
            fcntl.flock(port, fcntl.LOCK_EX | fcntl.LOCK_NB)
            locked = False
        except BlockingIOError:
            locked = True
        assert locked == in_use, (os.ttyname(slave), locked)
    finally:
        os.close(port)


def native(binary, profile):
    evidence = profile/"wires"
    evidence.mkdir()
    archive = profile/"session-restore.json"
    vault = profile/"vault.json"
    settings = profile/"settings.json"
    with endpoints(evidence, official_baud_fields=True) as (hosts, slaves, sockets):
        expected_speeds = [(115200, 115200), (19200, 19200)]
        def write_hosts(items):
            vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": items, "keys": [], "snippets": [], "syncedAt": 0}}))

        def entry(h):
            return {"tabId": h["id"], "protocol": h["protocol"], "title": h["label"], "hostId": h["id"],
                    "address": h["hostname"], **({"selectedPort": h["port"]} if h["protocol"] == "telnet" else {})}

        def device_open(ui, index):
            for fd in Path(f"/proc/{ui.process.pid}/fd").iterdir():
                try:
                    if os.readlink(fd) == os.ttyname(slaves[index]):
                        return True
                except FileNotFoundError:
                    pass
            return False

        tabs = [entry(h) for h in hosts]
        sid = "serial-pane"
        work = {"explicitWorkspace": True, "viewMode": "focus", "focusedSessionId": sid,
                "root": {"type": "pane", "id": "leaf", "sessionId": sid},
                "panes": {sid: {**tabs[1], "tabId": sid}}}
        layout = {"tabs": tabs, "workspaces": {"serial": work}, "activeTabId": "vault", "savedAtMs": 0}
        write_hosts(hosts)
        prefs = {"showSftpTab": False, "shellOnlyTabNumberShortcuts": True, "hotkeyScheme": "pc",
                 "systemPrefs": {"restorePreviousSession": False}, "terminalSettings": {"startupCommandDelayMs": 0}}
        settings.write_text(json.dumps({"settings": prefs}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            time.sleep(.75)
            assert not sockets and not any(device_open(ui,i) for i in range(2))
            ui.request_close()
            ui.process.wait(timeout=10)

        phrase = "cold-device-pass"
        salt = os.urandom(32)
        key = hashlib.pbkdf2_hmac("sha256",phrase.encode(),salt,10000)
        verifier = {"saltB64": base64.b64encode(salt).decode(), "iterations": 10000,
                    "verificationHashB64": base64.b64encode(hashlib.sha256(key).digest()).decode()}
        prefs.update({"systemPrefs": {"restorePreviousSession": True}, "appLockEnabled": True})
        settings.write_text(json.dumps({"settings": prefs,"appLockVerifier": verifier}))
        archive.write_text(json.dumps(layout))
        with native_window(binary) as ui:
            ui.control("dialog", "Netcatty is locked")
            time.sleep(.75)
            assert not sockets and not any(device_open(ui,i) for i in range(2))
            ui.type_text(phrase)
            ui.key("Return")
            ui.control("frame", "Vaults")
            ui.wait("background Telnet and both serial devices",lambda: len(sockets)==1 and all(device_open(ui,i) for i in range(2)))
            assert json.loads(archive.read_text())["activeTabId"]=="vault"
            for slave, expected in zip(slaves, expected_speeds):
                assert port_speeds(slave) == expected, port_speeds(slave)
                check_port_lock(slave, True)
            ui.request_close()
            ui.process.wait(timeout=10)

        for slave in slaves:
            check_port_lock(slave, False)
        saved = json.loads(archive.read_text())
        by_tab = {t["tabId"]:t for t in saved["tabs"]}
        assert by_tab["omitted"]["protocol"]=="serial"
        assert by_tab["omitted"]["serialConfig"]["baudRate"]==19200
        assert by_tab["omitted"]["serialConfig"]["path"]==os.ttyname(slaves[1])
        assert saved["workspaces"]["serial"]["panes"][sid]["serialConfig"]["path"]==os.ttyname(slaves[0])
        altered = {**hosts[1], "hostname": "/dev/missing-after-edit",
                   "serialConfig": {**hosts[1]["serialConfig"], "path": "/dev/missing-after-edit","baudRate": 9600},
                   "startupCommand": "STORED-SERIAL-AFTER-EDIT"}
        write_hosts([hosts[0],altered])
        prefs["appLockEnabled"]=False
        settings.write_text(json.dumps({"settings":prefs}))
        # Also exercise the embedded single-tab device shape without a per-pane layout.
        del saved["workspaces"]["omitted"]
        archive.write_text(json.dumps(saved))
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.wait("edited and deleted serial profiles reached their archived devices",
                    lambda: len(sockets)==2 and all(device_open(ui,i) for i in range(2)))
            ui.wait("current saved startup command on original serial port",
                    lambda: b"STORED-SERIAL-AFTER-EDIT" in (evidence/"serial").read_bytes())
            assert b"STORED-SERIAL-AFTER-EDIT" not in (evidence/"omitted").read_bytes()
            for i, name in enumerate(("telnet","serial","omitted"),1):
                ui.key(f"ctrl+{i}")
                ui.wait("selected "+name,lambda:json.loads(archive.read_text())["activeTabId"]==name)
                ui.control("toggle button","Compose Bar")
                ui.click(870,390)
                text = "LINE-"+name
                ui.type_text(text)
                ui.key("Return")
                def received():
                    return bytes(sockets[-1]) if name=="telnet" else (evidence/name).read_bytes()
                ui.wait("first input reached "+name,lambda: text.encode() in received())
                assert received().count(text.encode())==1
            assert [port_speeds(slave) for slave in slaves] == expected_speeds
            ui.request_close()
            ui.process.wait(timeout=10)
        print("Vault stayed active as one Telnet socket and two serial PTYs opened after unlock. Saved, "
              "edited and deleted serial hosts kept their physical ports and baud rates. Every first input "
              "reached its intended wire once; only the saved serial host ran the current startup command.")


def reference(source):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        with endpoints(root) as (hosts, _, sockets):
            done = threading.Event()
            def mirror_telnet():
                while not done.wait(.08):
                    if sockets:
                        (root/"telnet").write_bytes(bytes(sockets[-1]))
            mirror=threading.Thread(target=mirror_telnet,daemon=True)
            mirror.start()
            try:
                env=dict(os.environ,NETCATTY_COLD_LINES="1",NETCATTY_CWD_FIXTURE=json.dumps(hosts),
                         NETCATTY_LAB_EVIDENCE=tmp)
                subprocess.run(["xvfb-run","-a","node",str(Path(__file__).with_name("restore-cwd-reference.cjs")),source],
                               env=env,check=True)
            finally:
                done.set()
                mirror.join()


if __name__=="__main__":
    if len(sys.argv)==3 and sys.argv[1]=="--reference":
        reference(sys.argv[2])
    else:
        run_private(native,"cold-lines-x11.py BINARY or --reference ELECTRON_CHECKOUT")
