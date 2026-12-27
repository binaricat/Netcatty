"""Verify terminal directory navigation using a real interactive SSH shell and its SFTP sidebar."""
import json
import os
from pathlib import Path
import runpy
import time
from native_x11 import native_window, run_private
from sftp_credentials_sidebar import access, history

fixture=runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
editor=runpy.run_path(str(Path(__file__).with_name("remote-copy-sftp-editor-x11.py")))
SEARCH="Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."
HOME="/home/nctclone"

def exercise(binary, profile):
    follow_case = os.environ.get("NETCATTY_SFTP_FOLLOW_CASE")
    with fixture["openssh"]() as (container,port,_,password):
        docker=fixture["docker"]
        def remote(*args):
            return docker("exec","-u","nctclone",container,*args)
        remote("sh","-ec","cd && mkdir shell-a shell-b manual && touch shell-a/only-a shell-b/only-b manual/only-manual && echo initial > manual/draft.txt")
        host={"id":"follow","protocol":"ssh","hostname":"127.0.0.1","username":"nctclone","label":"Follow source",
              "port":port,"authMethod":"password","password":password,"tags":[],"sftpFollowTerminalCwd":False,
              "startupCommand":"cd ~/shell-a && tty > /tmp/follow-tty && pwd -P > /tmp/follow-cwd"}
        vault=profile/"vault.json"
        vault.write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":[host],"keys":[],"snippets":[],"syncedAt":0}}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"sftpFollowTerminalCwd":True,"fileAssociations":[{"extension":"txt","opener":"builtin-editor"}],"terminalSettings":{"verifyHostKeys":False}}}))
        if follow_case == "unpaired":
            (profile / "sftp-transfer-center.json").write_text(json.dumps(history(host)))
        with native_window(binary) as ui:
            def bounds(node):
                return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            def click(node):
                r=bounds(node);ui.click(r.x+r.width//2,r.y+r.height//2)
            def button(name):
                return ui.control(None,name)
            def file(name):
                return ui.wait("file row "+name,lambda: ui.find("list item",name) or ui.find("tree item",name))
            if follow_case == "unpaired":
                verify_local_shell = access(ui, profile)
                file("shell-a")
                assert ui.find(None, "Go to terminal directory") is None
                assert ui.find(None, "Follow terminal directory") is None
                verify_local_shell()
                print("A remote upload target in the local terminal sidebar had no terminal directory controls", flush=True)
                return
            def shell(cmd):
                ui.click(340,410);ui.type_text(cmd);ui.key("Return")
            def saved_follow():
                return json.loads(vault.read_text())["payload"]["hosts"][0]["sftpFollowTerminalCwd"]
            def where(path):
                ui.wait("shell at "+path,lambda:remote("sh","-c","cat /tmp/follow-cwd 2>/dev/null || true")==path)
            def sidebar_path(path):
                click(button("Edit path"));e=ui.control("entry","/path/to/directory");ui.type_text(path)
                ui.wait("typed path",lambda:ui.atspi.Text.get_text(e,0,-1)==path);ui.key("Return")
            def command(target,wait=False):
                delay="while test ! -e /tmp/allow-follow; do sleep .1; done; " if wait else ""
                return delay+"cd ~/"+target+r''' && printf '\033]7;file://localhost%s\007' "$PWD" && pwd -P > /tmp/follow-cwd'''
            ui.control("entry",SEARCH);ui.key("ctrl+j");ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"]);time.sleep(.3);ui.key("Return")
            toggle=bounds(ui.control("toggle button","Compose Bar"))
            ui.wait("interactive SSH shell",lambda:"Starting session: shell" in docker("exec",container,"cat","/tmp/remote-copy-sshd.log"))
            # The configured startup command emits no OSC 7. Go must query the actual shell.
            where(HOME+"/shell-a")
            ui.click(toggle.x+toggle.width//2-52,toggle.y+toggle.height//2)
            file("manual")
            for label in ("Go to terminal directory", "Follow terminal directory"):
                geometry = bounds(button(label))
                print(f"{label} {geometry.width}×{geometry.height} px", flush=True)
            click(button("Go to terminal directory"));file("only-a")
            assert saved_follow() is False
            print("manual Go while disabled read the shell directory",flush=True)
            if follow_case == "retry":
                sidebar_path(HOME + "/manual")
                file("only-manual")
                shell("touch /tmp/foreground-started; sleep 9")
                ui.wait("foreground job running", lambda: remote(
                    "sh", "-c", "test ! -f /tmp/foreground-started || echo ready"
                ) == "ready")

                def requests():
                    log = docker("exec", container, "cat", "/tmp/remote-copy-sshd.log")
                    return log.count("Starting session: command")

                before = requests()
                click(button("Follow terminal directory"))
                ui.wait("three real SSH directory attempts", lambda: requests() >= before + 3)
                time.sleep(.6)
                assert requests() == before + 3
                file("only-manual")
                ui.click(340, 410)
                ui.key("ctrl+c")
                shell(command("shell-b"))
                where(HOME + "/shell-b")
                file("only-b")
                print("Three failed queries kept the manual directory until a real new shell report", flush=True)
                return
            click(button("Follow terminal directory"));ui.wait("host override enabled",saved_follow)
            time.sleep(.9);sidebar_path(HOME+"/manual");file("only-manual")
            time.sleep(.8);file("only-manual")
            shell(command("shell-b",True))
            r=bounds(file("draft.txt"));ui.open_menu(r.x+40,r.y+r.height//2,"Open");ui.click_control("menu item","Open")
            editor["assert_editor_contents"](ui,"initial\n")
            ui.type_text("draft-written");ui.wait("unsaved editor draft",lambda:editor["editor_has_text"](ui,"draft-written",focused=True))
            remote("touch","/tmp/allow-follow");where(HOME+"/shell-b");time.sleep(.5);file("only-manual")
            ui.key("ctrl+s");ui.control("status bar","Saved successfully");ui.wait("saved actual draft",lambda:remote("cat",HOME+"/manual/draft.txt")=="draft-written")
            ui.click(25,425);file("only-b")
            print("manual folder retained, dirty draft saved to its owner, then followed the shell",flush=True)
            shell("cd ~/shell-a && pwd -P > /tmp/follow-cwd");where(HOME+"/shell-a");file("only-a")
            shell("cd ~/shell-b && pwd -P > /tmp/follow-cwd");where(HOME+"/shell-b");file("only-b")
            print("ordinary SSH commands without OSC 7 followed the active shell in both directions",flush=True)
            shell(command("shell-a"));where(HOME+"/shell-a");file("only-a")
            remote("sh","-ec","rm -f /tmp/netcatty-probe-log && touch /tmp/netcatty-park-probe")
            try:
                shell("cd ~/shell-b && pwd -P > /tmp/follow-cwd");where(HOME+"/shell-b")
                ui.wait("post-command SSH probe in progress",lambda:remote("sh","-c","test ! -s /tmp/netcatty-probe-log || echo reading")=="reading")
                remote("sh","-ec",r"""printf '\033]7;file://localhost/home/nctclone/shell-a\007' > "$(cat /tmp/follow-tty)" """)
                time.sleep(.15)
            finally:
                remote("rm","-f","/tmp/netcatty-park-probe")
            time.sleep(.65);file("only-a")
            print("new live shell report won over the delayed older SSH directory result",flush=True)
            shell(command("shell-b"));where(HOME+"/shell-b");file("only-b")

            click(button("Follow terminal directory"));ui.wait("host override disabled",lambda:not saved_follow())
            shell(command("shell-a"));where(HOME+"/shell-a");time.sleep(.5);file("only-b")
            click(button("Go to terminal directory"));file("only-a")
            remote("sh","-ec","rm -f /tmp/netcatty-probe-log && touch /tmp/netcatty-park-probe")
            try:
                remote("sh","-ec",r"""printf '\033]7;file://localhost/home/nctclone/shell-b\007' > "$(cat /tmp/follow-tty)" """)
                time.sleep(.4)
                click(button("Go to terminal directory"));file("only-b")
                click(button("Follow terminal directory"));ui.wait("follow enabled after a live report",saved_follow)
                time.sleep(.5);file("only-b");where(HOME+"/shell-a")
                assert remote("sh","-ec","test ! -s /tmp/netcatty-probe-log && echo unused")=="unused"
            finally:
                remote("rm","-f","/tmp/netcatty-park-probe")
            print("Go and initial Follow used reported B while real shell remained A without a backend query",flush=True)
            assert json.loads((profile/"settings.json").read_text())["settings"]["sftpFollowTerminalCwd"] is True
            print("disabling Follow kept its host override; manual Go still worked",flush=True)

if __name__=="__main__":
    run_private(exercise,__doc__)
