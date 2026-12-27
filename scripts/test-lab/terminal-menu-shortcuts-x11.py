#!/usr/bin/env python3
"""Check shortcut hints, their registered key and the resulting Bash/clipboard action."""
import json
import shlex
import subprocess
from pathlib import Path

from native_x11 import native_window, run_private


def exercise(binary, profile):
    tab = {"tabId":"local-shortcuts", "title":"Key lab", "protocol":"local", "address":"localhost",
           "localShell":"/bin/bash", "localShellArgs":["--noprofile","--norc"]}
    restore = {"tabs":[tab], "activeTabId":tab["tabId"], "workspaces":{}, "savedAtMs":0}
    custom = {
        "select-all":{"pc":"F5"}, "copy":{"pc":"F6","extra":[{"pc":"Ctrl + C"}]}, "paste":{"pc":"F7"},
        "paste-selection":{"pc":"Ctrl + Alt + Shift + PageDown"},
        "clear-buffer":{"pc":"Disabled","extra":[{"pc":"F8"}]},
        # Reassign the PC default for split-right to Search.
        "search-terminal":{"pc":"Ctrl + Shift + E"},
        "split-horizontal":{"pc":"F9"}, "close-session":{"pc":"F10"},
    }
    pc = ["Ctrl+Shift+C","Ctrl+Shift+V","Ctrl+Shift+X","Ctrl+Shift+A","Ctrl+Shift+K","Ctrl+F","Ctrl+Shift+D","Ctrl+Shift+E"]
    mac = ["⌘C","⌘V","⇧⌘X","⌘A","⌃⌘K","⌘F","⌘D","⇧⌘D"]
    ids = ["Copy","Paste","Paste Selection","Select All","Clear Buffer","Search","Split Down","Split Right"]
    widths = {}
    for case, scheme, overrides, expected in [
        ("pc","pc",{},pc), ("mac","mac",{},mac), ("disabled","disabled",custom,[None]*8),
        ("custom","pc",custom,["F6","F7","Ctrl+Alt+Shift+PageDown","F5","F8","Ctrl+Shift+E","F9",None]),
    ]:
        (profile/"session-restore.json").write_text(json.dumps(restore))
        (profile/"settings.json").write_text(json.dumps({"schemaVersion":1,"settings":{
            "hotkeyScheme":scheme,"customKeyBindings":overrides,
            "terminalSettings":{"clearWipesScrollback":True,"confirmBeforeMultilinePaste":True,"multilinePasteConfirmMinLines":2}}}))
        with native_window(binary) as ui:
            ui.wait("restored Bash",lambda:len(ui.pty_masters())==1)
            def command(cmd):
                ui.type_text(cmd)
                ui.key("Return")
            def dismiss():
                ui.key("Escape")
                ui.wait("menu dismissed",lambda:not ui.find("menu item","Split Down"))
            def clip(text):
                subprocess.run(["xclip","-selection","clipboard"],input=text,text=True,check=True,
                               stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
            def clipboard():
                return subprocess.check_output(["xclip","-selection","clipboard","-out"],text=True,timeout=5)
            def check(label, hint):
                row = ui.control("menu item",label)
                labels = [n.get_name() for n in ui.children(row) if n and n.get_role_name()=="label"]
                assert labels==([hint] if hint else []),(case,label,labels,hint)
            ui.click(440,300)
            ready=profile/(case+".ready")
            command("printf 'KEY%s\\n' 'CANVASMARK'; touch "+shlex.quote(str(ready)))
            ui.wait("acknowledged input",ready.exists)
            ui.open_menu(400,280,"Select All")
            menu=next(n for n in ui.elements() if n.get_role_name()=="menu")
            widths[case]=menu.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW).width
            for label, hint in zip(ids,expected):
                check(label,hint)
            dismiss()
            if case=="custom":
                clip("before-copy")
                ui.key("F5")
                ui.key("F6")
                ui.wait("custom Select All + Copy writes real Bash output",lambda:"KEYCANVASMARK" in clipboard())
                ui.key("ctrl+alt+shift+Next")
                ui.control("button","Send line by line")
                ui.click_control("button","Cancel")
                ui.wait("Paste Selection canceled",lambda:not ui.find("button","Send line by line"))
                ui.click(450,305)
                pasted=profile/"pasted"
                clip("printf arrived > "+shlex.quote(str(pasted)))
                ui.key("F7")
                ui.key("Return")
                ui.wait("custom Paste sent clipboard to Bash",lambda:pasted.exists() and pasted.read_text()=="arrived")
                # With no selection an arbitrary Copy remains a safe no-op.
                # Plain Ctrl+C still interrupts the child even when bound to Copy.
                childfile=profile/"interrupt-child"
                command("sh -c "+shlex.quote("echo $$ > "+shlex.quote(str(childfile))+"; exec sleep 20"))
                child_pid=ui.wait("foreground child PID",lambda:childfile.exists() and childfile.read_text().strip())
                ui.key("F6")
                assert Path("/proc",child_pid).exists()
                ui.key("ctrl+c")
                ui.wait("configured unselected Ctrl+C interrupts the foreground child",lambda:not Path("/proc",child_pid).exists())
                ui.key("ctrl+shift+e")
                ui.control("entry","Search...")
                assert len(ui.pty_masters())==1
                ui.key("Escape")
                ui.wait("search closed",lambda:not ui.find("entry","Search..."))
                ui.click(450,305)
                ui.key("F8")
                ui.key("F5")
                clip("after-clear")
                ui.key("F6")
                assert "KEYCANVASMARK" not in clipboard()
                ui.click(450,305)
                ui.key("F9")
                ui.wait("custom split acquired second independent PTY",lambda:len(ui.pty_masters())==2)
                ui.open_menu(200,300,"Close terminal")
                check("Close terminal","F10")
                dismiss()
                ui.key("F10")
                ui.wait("custom close released focused PTY",lambda:len(ui.pty_masters())==1)
            elif case == "pc":
                ui.key("ctrl+shift+d")
                ui.wait("default Split Down starts a new Bash", lambda: len(ui.pty_masters()) == 2)
                ui.key("ctrl+shift+e")
                ui.wait("default Split Right starts another Bash", lambda: len(ui.pty_masters()) == 3)
            elif case=="disabled":
                # Compare the same shifted and plain chords in one real foreground
                # PTY. An unbound Ctrl+Shift+D must never turn into Ctrl+D (EOF).
                ready, received = profile/"raw.ready", profile/"raw.result"
                probe=profile/"read-key.py"
                probe.write_text("import os,select,sys,termios,tty\n"
                                 "from pathlib import Path\n"
                                 "saved=termios.tcgetattr(0)\n"
                                 "try:\n"
                                 " tty.setraw(0); Path(sys.argv[1]).touch()\n"
                                 " data=b''\n"
                                 " while not data.endswith(b'z') and select.select([0],[],[],5)[0]: data+=os.read(0,32)\n"
                                 " Path(sys.argv[2]).write_bytes(data)\n"
                                 "finally: termios.tcsetattr(0,termios.TCSANOW,saved)\n")
                command("python3 " + " ".join(shlex.quote(str(path)) for path in (probe,ready,received)))
                ui.wait("foreground program accepts raw input",ready.exists)
                ui.type_text("g")
                for mods, sentinel in (("ctrl+shift+","h"),("ctrl+","z")):
                    for key in "dekaig":
                        ui.key(mods+key)
                    ui.type_text(sentinel)
                ui.wait("foreground program records the complete sequence", received.exists)
                assert received.read_bytes().hex() == "676804050b0109077a", received.read_bytes().hex()
                assert len(ui.pty_masters())==1
            print(case, dict(zip(ids,expected)), "width", widths[case], flush=True)
    assert widths["disabled"] <= widths["mac"] <= widths["pc"] < widths["custom"],widths


if __name__ == "__main__":
    run_private(exercise, __doc__)
