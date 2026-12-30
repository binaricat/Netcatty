#!/usr/bin/env python3
"""Exercise script overlays on two live OpenSSH sessions, including a compact terminal."""
import json
import os
from pathlib import Path
import runpy
import sys
import time

lab = Path(os.environ.get("NETCATTY_TEST_LAB", Path(__file__).resolve().parent))
sys.path.insert(0, str(lab))
from native_x11 import native_window, run_private

ssh = runpy.run_path(str(lab / "session-cwd-x11.py"))
observe = runpy.run_path(str(lab / "force-prompt-line-x11.py"))["observe"]
sources = {
    "A": """await nct.screen.sendLine("tty >/tmp/banner-A-tty; while test ! -f /tmp/release-A; do sleep .1; done; printf 'BAN%s\\\\n' NER-READY");
nct.progress.start("Deploy stages", 5);
nct.progress.set(3, "Waiting for worker");
await nct.screen.waitForText("BANNER-READY", 80000);
nct.progress.done();
await nct.screen.sendLine("printf ack >/tmp/banner-A-finish");""",
    "B": """await nct.screen.sendLine("tty >/tmp/banner-B-tty; printf fake-private >/tmp/banner-secret", {sensitive: true});
await nct.sleep(3000);
throw new Error("remote script failed its check");""",
    "C": """await nct.screen.sendLine("printf unrelated >/tmp/banner-C-finish");""",
}


def exercise(binary, profile):
    with ssh["openssh"]() as (container, port, password):
        base = {"hostname":"127.0.0.1", "protocol":"ssh", "os":"linux", "username":"cwdtest",
                "tags":[], "port":port, "password":password, "authMethod":"password"}
        hosts = [dict(base, id=name, label="Banner "+name) for name in ("A","B")]
        snippets = [{"id":name, "label":"Script "+name, "language":"javascript", "kind":"script",
                     "targetsAllHosts":True, "command":command} for name,command in sources.items()]
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1, "payload":{
            "hosts":hosts, "snippets":snippets, "keys":[], "syncedAt":0}}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"terminalSettings":{
            "verifyHostKeys":False, "rightClickBehavior":"select-word", "copyOnSelect":True}}}))

        def remote_file(name):
            return ssh["docker"]("exec",container,"sh","-c",f"cat /tmp/banner-{name} 2>/dev/null || true")

        with native_window(binary) as ui:
            ui.control("frame","Vaults")
            for name in ("B","A"):
                ssh["open_host"](ui, "Banner "+name)
                observe(ui,"connected real SSH",lambda rows:rows and rows[-1].endswith(("$","#")))
                ui.click(420,300)
                ui.type_text("tty >/tmp/banner-login-"+name)
                ui.key("Return")
                ui.wait("independent terminal "+name,lambda:remote_file("login-"+name))
            assert remote_file("login-A") != remote_file("login-B")

            def rect(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

            def banner(tag):
                return next((n for n in ui.elements() if n.get_role_name()=="panel"
                             and (n.get_name() or "").startswith("Script "+tag+" ")), None)

            def banner_button(tag, label):
                def find():
                    node=banner(tag)
                    stack=[node] if node else []
                    while stack:
                        n=stack.pop()
                        if n.get_role_name()=="button" and n.get_name()==label:
                            return n
                        stack.extend(child for child in ui.children(n) if child)
                    return None
                return ui.wait(f"{tag} banner button {label}",find)

            def click_banner(tag, label):
                b=rect(banner_button(tag,label))
                ui.click(b.x+b.width//2,b.y+b.height//2)

            def switch(name):
                ui.click_control("page tab","Banner "+name)
                ui.control("frame","Banner "+name)

            def scripts():
                log=rect(ui.control("toggle button","Start session log"))
                ui.click(log.x+38,log.y+12)

            def launch(tag):
                scripts()
                ui.click_control("button","Library")
                ui.click(1000,152+32*("ABC".index(tag)))
                ui.wait("real script dispatched "+tag,lambda:remote_file("C-finish" if tag=="C" else tag+"-tty"))
                scripts()

            assert not banner("A")
            launch("A")
            a=ui.wait("A reports real progress and waits for terminal output",
                      lambda:(n if (n:=banner("A")) and "3/5" in n.get_name() and "Waiting for BANNER-READY" in n.get_name() else None))
            text=a.get_name()
            print("real progress and wait",text,flush=True)
            assert "2 operations" in text and "Sent:" not in text and "waitForText" in text,text
            a_rect=rect(a)
            tab=rect(ui.control("page tab","Banner A"))
            print("regular banner xywh", (a_rect.x,a_rect.y,a_rect.width,a_rect.height), "tab", (tab.x,tab.y,tab.width,tab.height),flush=True)
            assert (a_rect.y-(tab.y+tab.height),a_rect.height)==(34,46),(a_rect,tab)
            assert (rect(banner_button("A","Pause")).width,rect(banner_button("A","Pause")).height)==(28,28)
            time.sleep(1.25)
            assert banner("A").get_name()==text, (text,banner("A").get_name())
            click_banner("A","Pause")
            ui.wait("A paused on its own waiting step",lambda:"Paused" in banner("A").get_name())
            click_banner("A","Resume")
            ui.wait("A resumed",lambda:"Paused" not in banner("A").get_name())
            if os.environ.get("SCRIPT_BANNER_STOP") == "1":
                # Start from a real panel button and find the target by normal Tab traversal.
                scripts()
                ui.click_control("button","Library")
                seen=[]
                for _ in range(60):
                    ui.key("shift+Tab")
                    time.sleep(.04)
                    stop=banner_button("A","Stop")
                    focus=next(((n.get_role_name(),n.get_name()) for n in ui.elements()
                                if n.get_state_set().contains(ui.atspi.StateType.FOCUSED)),None)
                    seen.append(focus)
                    if stop.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                        break
                else:
                    raise AssertionError(("banner Stop was not keyboard reachable",seen))
                ui.key("Return")
                ui.wait("waiting script exposes a completed cancellation",lambda:
                    any("Stopped by user" in (n.get_name() or "") for n in ui.elements()))
                print("keyboard Stop",seen,flush=True)
                ssh["docker"]("exec",container,"touch","/tmp/release-A")
                ui.click(425,380)
                ui.type_text("tty >/tmp/banner-after-stop")
                ui.key("Return")
                ui.wait("SSH accepts manual input after Stop",lambda:remote_file("after-stop")==remote_file("A-tty"))
                assert not remote_file("A-finish")
                print("cancelled cursor wait, second remote write absent",flush=True)
                return
            switch("B")
            assert not banner("A")
            launch("B")
            b=ui.wait("sensitive command masked on B",lambda:(n if (n:=banner("B")) and "[sensitive]" in n.get_name() else None))
            assert "fake-private" not in b.get_name() and "sleep " not in b.get_name().lower(),b.get_name()
            ui.open_menu(470,52,"Collapse to Floating Pill")
            ui.click_control("menu item","Collapse to Floating Pill")
            ui.wait("compact positioning",lambda:(n:=banner("B")) and rect(n).y-(tab.y+tab.height)==8)
            assert rect(banner("B")).height==46
            bounds=rect(banner("B"))
            print("compact banner xywh",(bounds.x,bounds.y,bounds.width,bounds.height),flush=True)
            error=ui.control("label","remote script failed its check")
            print("full error",error.get_name(),"available width",rect(error).width,flush=True)
            click_banner("B","Close")
            ui.wait("B failure dismissed",lambda:not banner("B"))
            switch("A")
            assert "3/5" in banner("A").get_name()
            assert remote_file("A-tty")!=remote_file("B-tty")
            ssh["docker"]("exec",container,"touch","/tmp/release-A")
            ui.wait("source script completes in correct SSH",lambda:remote_file("A-finish")=="ack")
            banner_button("A","Close")
            began=time.monotonic()
            assert "3/5" not in banner("A").get_name()
            switch("B")
            assert not banner("B")
            ui.open_menu(1255,55,"Show Host Info Bar")
            ui.click_control("menu item","Show Host Info Bar")
            launch("C")
            switch("A")
            ui.wait("A dismisses despite unrelated script C",lambda:not banner("A"))
            elapsed=time.monotonic()-began
            assert 4.0<=elapsed<7.3,elapsed
            print("Two SSH PTYs",remote_file("A-tty"),remote_file("B-tty"),"auto-dismiss",round(elapsed,2),flush=True)


if __name__=="__main__":
    run_private(exercise, "script-banner-x11.py PATH_TO_BINARY")
