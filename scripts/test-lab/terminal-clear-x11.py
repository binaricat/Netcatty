#!/usr/bin/env python3
"""Clear by menu and bound key under both scrollback settings, with a real Bash PTY."""
import json
import os
from pathlib import Path
import shlex
import subprocess
from native_x11 import native_window, run_private

def exercise(binary,profile):
    lab=Path(__file__).resolve().parent
    tab={"tabId":"clear","title":"Clear Bash","protocol":"local","address":"localhost",
         "localShell":"/bin/bash","localShellArgs":["--noprofile","--norc"]}
    for case in ("wipe","retain","margin","first","alt"):
        dest=profile/case
        dest.mkdir()
        logs=dest/"logs"
        logs.mkdir()
        rc=dest/"bashrc"
        # Start via Bash so no keystrokes are lost during attachment. Hold the
        # probe until the real PTY has resized from its 80×24 launch dimensions.
        start=dest/"start"
        rc.write_text("while test ! -e "+shlex.quote(str(start))+"; do sleep .04; done\n"+
                      "python3 "+" ".join(shlex.quote(str(p)) for p in (lab/"fixtures"/"terminal-clear-probe.py",dest,case))+"\n")
        tab["localShellArgs"]=["--noprofile","--rcfile",str(rc),"-i"]
        (profile/"session-restore.json").write_text(json.dumps({"tabs":[tab],"workspaces":{},"activeTabId":"clear","savedAtMs":0}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"hotkeyScheme":"pc",
            "customKeyBindings":{"clear-buffer":{"pc":"F8"}},
            "terminalSettings":{"clearWipesScrollback":case!="retain"},
            "systemPrefs":{"sessionLogsEnabled":True,"sessionLogsDir":str(logs),"sessionLogsFormat":"raw",
                           "sessionLogsTimestamps":False,"closeToTray":False}}}))
        with native_window(binary) as ui:
            def resized_pty():
                for index in ui.pty_masters():
                    with open(f"/dev/pts/{index}", "rb", buffering=0) as terminal:
                        size=os.get_terminal_size(terminal.fileno())
                        if size.columns>80 and size.lines>24:
                            return size
            ui.wait("restored Bash PTY has the window dimensions",resized_pty)
            start.touch()
            ui.click(400,360)
            ui.wait("emulator acknowledged initial cursor",lambda:(dest/"ready").exists())
            def action(label):
                ui.open_menu(400,280,label)
                ui.click_control("menu item",label)
                ui.wait("menu closed", lambda:not ui.find("menu item",label))
            if case in ("retain","first","margin"):
                action("Clear Buffer")
            else:
                ui.key("F8")
            # Every case starts a new app, while the X11 clipboard may still be
            # owned by a previous process. Wait for this window to replace it.
            sentinel="before "+case
            subprocess.run(["xclip","-selection","clipboard","-in"],input=sentinel,text=True,
                           stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,check=True)
            action("Select All")
            action("Copy")
            def copied():
                value=subprocess.check_output(["xclip","-selection","clipboard","-out"],text=True,timeout=4)
                return value if value!=sentinel else None
            content=ui.wait("current terminal selection on the clipboard",copied)
            if case in ("wipe","retain"):
                assert "PROMPT> typed-SUFFIX" in content and "BELOWMARK" not in content,repr(content)
                for line in ("HISTORYBEGIN","OLD1","OLD2"):
                    assert (line in content)==(case=="retain"),(case,line,repr(content[:200]))
            else:
                assert ("BELOWMARK" in content)==(case!="margin"),(case,repr(content))
                if case=="margin": assert "OLD1" in content and "PROMPT>" not in content,repr(content)
            ui.click(410,350)
            ui.type_text("z")
            ui.wait("foreground child read cursor response", lambda:(dest/"result.json").exists())
            before,after,data=json.loads((dest/"result.json").read_text())
            assert data=="7a",(case,before,after,data)
            expected=before if case in ("first","alt") else before.replace("[3;","[1;",1)
            assert before.startswith("\x1b[") and after==expected,(case,before,after,expected)
            def raw_log():
                for file in logs.rglob("*.log"):
                    raw=file.read_bytes()
                    if b"\x1b[6n\x1b[6n" in raw and b"BELOWMARK" in raw:
                        return file
            ui.wait("live raw log contains adjacent cursor queries across Clear", raw_log)
            print(case,"initial",repr(before),"final",repr(after),"input",data,flush=True)

if __name__=="__main__":
    run_private(exercise,__doc__)
