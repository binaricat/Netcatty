"""Verify Telnet socket identity, target ports and distinct input through GPUI copy actions."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socketserver
import subprocess
import threading
import time

from native_x11 import native_window, run_private


@contextmanager
def service(records, *, query_cursor=False, responses=None):
    streams = []

    class Record(socketserver.BaseRequestHandler):
        def handle(self):
            received = bytearray()
            pending = dict(responses or {})
            streams.append(received)
            records.append(received)
            time.sleep(.2)
            # Negotiate server echo and suppress-go-ahead before the first prompt.
            self.request.sendall(bytes([255,251,1,255,251,3]) + b"Local terminal fixture\r\n$ "
                                 + (b"\x1b[6n" if query_cursor else b""))
            try:
                while chunk := self.request.recv(4096):
                    received.extend(chunk)
                    for token in list(pending):
                        if token in received:
                            self.request.sendall(pending.pop(token))
            except OSError:
                pass

    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Record) as server:
        server.daemon_threads = True
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server.server_address[1], streams
        finally:
            server.shutdown()
            thread.join()


def exercise(binary, profile):
    cases = [("Copy Tab","saved"), ("Duplicate Session","saved"), ("Copy Tab to New Window","saved"),
             ("double click","saved"), ("Copy Tab","edited"), ("Copy Tab","deleted")]
    for i, (action, change) in enumerate(cases):
        root = profile / str(i)
        root.mkdir()
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(root)
        streams = []
        with service(streams) as (port, initial), service(streams) as (other_port, alternate):
            host = {"id":"telnet","label":"Telnet fixture","protocol":"telnet","hostname":"127.0.0.1","port":port,
                    "telnetPort":port,"username":"","os":"linux","tags":[]}
            if change=="deleted":
                host["port"] = other_port
            vault = root / "vault.json"
            vault.write_text(json.dumps({"schemaVersion":1, "payload":{"hosts":[host],"keys":[],"snippets":[],"syncedAt":0}}))
            (root / "settings.json").write_text(json.dumps({"settings":{"terminalSettings":{"tabDoubleClickBehavior":"copy"}}}))
            restore = root / "session-restore.json"
            def tab_ids():
                return [tab["tabId"] for tab in json.loads(restore.read_text())["tabs"]]
            with native_window(binary) as ui:
                ui.control("frame","Vaults")
                ui.key("ctrl+j")
                field=ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(host["label"])
                ui.wait("matching host",lambda:ui.atspi.Text.get_text(field,0,-1)==host["label"])
                time.sleep(.18)
                ui.key("Return")
                ui.wait("source TCP client",lambda:len(streams)==1)
                ui.control("toggle button","Compose Bar")
                old=tab_ids()[0]
                def send(index, label):
                    token=label.encode()
                    next_send=0
                    def received():
                        nonlocal next_send
                        if token in streams[index]:
                            return True
                        if time.monotonic()>=next_send:
                            if any(token in buf for j,buf in enumerate(streams) if j!=index):
                                raise AssertionError(f"{label} reached another terminal")
                            ui.click(310,410)
                            ui.type_text(label)
                            ui.key("Return")
                            next_send=time.monotonic()+1
                    try:
                        ui.wait("bytes on expected socket "+label,received)
                    except AssertionError:
                        print("Socket transcripts", [bytes(s) for s in streams],flush=True)
                        raise
                    assert all(token not in buf for j,buf in enumerate(streams) if j!=index)
                send(0,"BEFORE")
                tab_x=153
                if change=="edited":
                    ui.open_menu(tab_x,22,"Edit host")
                    ui.click_control("menu item","Edit host")
                    field=ui.wait("current Telnet port editor",lambda:next((n for n in ui.elements()
                        if n.get_role_name()=="entry" and n.get_text_iface() and ui.atspi.Text.get_text(n,0,-1)==str(port)),None))
                    bounds=field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x+8,bounds.y+bounds.height//2)
                    ui.key("ctrl+a")
                    ui.type_text(str(other_port))
                    # The work-surface editor uses the fixed full-width Save footer.
                    ui.click(1068,770)
                    ui.wait("saved dedicated Telnet port",lambda:json.loads(vault.read_text())["payload"]["hosts"][0].get("telnetPort")==other_port)
                if change=="deleted":
                    ui.click(16,22)
                    ui.control("frame","Vaults")
                    ui.open_menu(440,220,"Delete")
                    ui.click_control("menu item","Delete")
                    dialog = ui.wait("delete confirmation",lambda:next((n for n in ui.elements()
                                     if n.get_role_name()=="dialog" and "Delete Host" in n.get_name()),None))
                    bounds=dialog.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x+bounds.width-42,bounds.y+bounds.height-35)
                    ui.wait("removed host",lambda:not json.loads(vault.read_text())["payload"]["hosts"])
                    tab_x=180
                    ui.click(tab_x,22)
                    ui.control("toggle button","Compose Bar")
                if action=="double click":
                    ui.xdo("mousemove","--window",ui.window,tab_x,22,"click","--repeat",2,1)
                else:
                    ui.open_menu(tab_x,22,action)
                    if i==0:
                        rows={}
                        for name in ("Copy Tab","Copy Tab to New Window","Duplicate Session"):
                            bounds=ui.control("menu item",name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                            rows[name]=(bounds.width,bounds.height)
                        print("GPUI remote menu row sizes",rows,flush=True)
                    ui.click_control("menu item",action)
                ui.wait("independent TCP client",lambda:len(streams)==2)
                assert len(initial) == (2 if change=="saved" else 1)
                assert len(alternate) == (0 if change=="saved" else 1)
                main=ui.window
                if action=="Copy Tab to New Window":
                    def find_peer():
                        windows=ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").split()
                        return next((w for w in windows if w!=main),None)
                    ui.window=ui.wait("peer",find_peer)
                    ui.xdo("windowfocus","--sync",ui.window)
                send(1,"CLONED")
                if ui.window!=main:
                    assert tab_ids()==[old]
                    ui.request_close()
                    ui.window=main
                    ui.xdo("windowfocus","--sync",main)
                else:
                    assert len(tab_ids())==2 and tab_ids()[0]==old
                    ui.click(tab_x,22)
                send(0,"SOURCE")
                print(action,change,"new TCP connection on the expected Telnet port, isolated input and live source.",flush=True)


if __name__ == "__main__":
    run_private(exercise,__doc__)
