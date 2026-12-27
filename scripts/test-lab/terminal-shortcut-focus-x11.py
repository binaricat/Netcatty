#!/usr/bin/env python3
"""Check focused editing, a notes sidebar, and the copied peer window against live Bash."""
import json
import shlex
import time
from pathlib import Path
from native_x11 import native_window,run_private

def exercise(binary,profile):
    tab={"tabId":"focus","title":"Focus Bash","protocol":"local","address":"localhost","localShell":"/bin/bash","localShellArgs":["--noprofile","--norc"]}
    (profile/"session-restore.json").write_text(json.dumps({"tabs":[tab],"workspaces":{},"activeTabId":"focus","savedAtMs":0}))
    (profile/"settings.json").write_text(json.dumps({"settings":{"hotkeyScheme":"pc","customKeyBindings":{
        "split-horizontal":{"pc":"F9"},"search-terminal":{"pc":"F7"},"select-all":{"pc":"F5"}}}}))
    with native_window(binary) as ui:
        ui.wait("Bash",ui.pty_masters)
        def pid(name):
            ui.click(330,310)
            f=profile/name
            ui.type_text("echo $$ > "+shlex.quote(str(f)))
            ui.key("Return")
            return ui.wait("Bash PID "+name,lambda:f.exists() and f.read_text().strip())
        original=pid("main.pid")
        def search():
            ui.key("F7")
            field=ui.control("entry","Search...")
            ui.type_text("abc")
            ui.key("Home")
            ui.key("Right")
            ui.type_text("X")
            ui.key("F9")
            ui.wait("search field edited at cursor",lambda:ui.atspi.Text.get_text(field,0,-1)=="aXbc")
            ui.key("Escape")
            ui.wait("search closes",lambda:not ui.find("entry","Search..."))
        search()
        assert len(ui.pty_masters())==1
        main=ui.window
        ui.open_menu(153,22,"Copy Tab to New Window")
        ui.click_control("menu item","Copy Tab to New Window")
        def popup():
            ids=ui.xdo("search","--all","--onlyvisible","--pid",ui.process.pid,"--name",".*").splitlines()
            return next((w for w in ids if w!=main),None)
        ui.window=ui.wait("peer",popup)
        ui.xdo("windowfocus","--sync",ui.window)
        clone=pid("clone.pid")
        assert original!=clone
        search()
        assert len(ui.pty_masters())==2
        ui.request_close()
        ui.wait("peer closed",lambda:not Path("/proc",clone).exists() and len(ui.pty_masters())==1)
        ui.window=main
        ui.xdo("windowfocus","--sync",main)
        assert pid("after-peer.pid")==original
        print("Search retains text and arrows; focused shortcut acts in the separately owned terminal",flush=True)

        ctl=ui.control("toggle button","Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(ctl.x+38,ctl.y+12)
        lib=ui.control("button","Library").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(lib.x+191,lib.y-24)
        ui.wait("New Note tab",lambda:ui.find("button","New Note") or ui.find("button","Library"))
        time.sleep(.2)
        ui.click(lib.x+161,lib.y+12)
        ui.click_control("button","New Note")
        note=ui.control("entry","Write Markdown notes for this host...")
        r=note.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(r.x+12,r.y+10)
        ui.type_text("note")
        ui.key("F9")
        ui.key("F7")
        ui.key("Return")
        ui.type_text("body")
        ui.wait("Notes owns Enter and text",lambda:ui.atspi.Text.get_text(note,0,-1)=="note\nbody")
        assert len(ui.pty_masters())==1 and not ui.find("entry","Search...")
        print("Notes keeps typed body/newline; registered terminal Search and Split are inactive there",flush=True)
if __name__=="__main__": run_private(exercise,__doc__)
