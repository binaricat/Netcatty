"""Upload through the sidebar's real file chooser while its terminal changes directory."""
import hashlib
import json
import os
from pathlib import Path
import runpy
import time
from native_x11 import native_window, run_private

LAB=Path(__file__).resolve().parent
fixture=runpy.run_path(str(LAB/"remote-copy-x11.py"))
portal=runpy.run_path(str(LAB/"note-export-x11.py"))
SIZE=256<<20

def exercise(binary,profile):
    folder=profile/"upload"
    folder.mkdir()
    source=folder/"follow-upload.bin"
    bookmarks=Path(os.environ["XDG_CONFIG_HOME"])/"gtk-3.0/bookmarks"
    bookmarks.parent.mkdir(exist_ok=True)
    bookmarks.write_text(folder.as_uri()+" Follow upload folder\n")
    with source.open("wb") as out:
        out.write(b"follow-source");out.truncate(SIZE)
    with source.open("rb") as reader:
        digest=hashlib.file_digest(reader,"sha256").hexdigest()
    with fixture["openssh"]() as (container,port,_,password), portal["desktop_portal"]():
        docker=fixture["docker"]
        def remote(cmd):
            return docker("exec","-u","nctclone",container,"sh","-ec",cmd)
        remote("cd && mkdir shell-a shell-b && touch shell-a/only-a shell-b/only-b")
        host={"id":"follow","protocol":"ssh","hostname":"127.0.0.1","username":"nctclone","label":"Upload source","port":port,
              "authMethod":"password","password":password,"tags":[],"sftpFollowTerminalCwd":True}
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":[host],"keys":[],"snippets":[],"syncedAt":0}}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"terminalSettings":{"verifyHostKeys":False}}}))
        with native_window(binary) as ui:
            def row(name):
                return ui.wait("listed "+name,lambda:ui.find("list item",name) or ui.find("tree item",name))
            def size():
                return int(remote("stat -c %s ~/shell-a/follow-upload.bin 2>/dev/null || echo 0"))
            ui.control("frame","Vaults");ui.key("ctrl+j");ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"]);time.sleep(.3);ui.key("Return")
            toggle=ui.control("toggle button","Compose Bar").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.wait("interactive shell",lambda:"Starting session: shell" in docker("exec",container,"cat","/tmp/remote-copy-sshd.log"))
            ui.click(340,410)
            ui.type_text(r'''cd ~/shell-a && printf '\033]7;file://localhost%s\007' "$PWD" && until test -s follow-upload.bin; do sleep .03; done; stat -c %s follow-upload.bin >/tmp/follow-bytes; cd ~/shell-b && printf '\033]7;file://localhost%s\007' "$PWD"''')
            ui.key("Return");ui.click(toggle.x+toggle.width//2-52,toggle.y+toggle.height//2)
            row("only-a")
            go=ui.control(None,"Go to terminal directory").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            follow=ui.control(None,"Follow terminal directory").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(follow.x+follow.width//2+2*(follow.x-go.x),follow.y+follow.height//2)
            picker=ui.wait("stock GTK Open File",lambda:portal["picker_id"]("Open File"))
            ui.xdo("windowraise",picker,"windowfocus","--sync",picker)
            gtk=runpy.run_path(str(LAB/"note-export-chooser.py"))
            frame=ui.wait("Open File chooser",lambda:gtk["gtk_title"]("Open File"))
            gtk["click"](ui.wait("upload source bookmark",lambda:gtk["find"](frame,"label","Follow upload folder")))
            def only_source():
                files=gtk["find"](frame,"table","Files")
                if files and files.get_table_iface() and files.get_table_iface().get_n_rows()==1:
                    return files.get_table_iface().get_accessible_at(0,0)
            gtk["click"](ui.wait("single source",only_source))
            def choose():
                upload=gtk["find"](frame,"button","Upload")
                if upload and upload.get_state_set().contains(ui.atspi.StateType.SENSITIVE):
                    gtk["activate"](upload);return True
            ui.wait("select upload file",choose)
            row("only-b");observed=int(remote("cat /tmp/follow-bytes"));displayed=size()
            ui.wait("GTK picker closed",lambda:not gtk["gtk_title"]("Open File"))
            assert 0<observed<=displayed<SIZE,(observed,displayed,SIZE)
            deadline=time.monotonic()+90
            while size()!=SIZE:
                if time.monotonic()>=deadline:raise AssertionError("upload did not finish")
                time.sleep(.2)
            assert remote("sha256sum ~/shell-a/follow-upload.bin").split()[0]==digest
            assert remote("test ! -e ~/shell-b/follow-upload.bin && echo ok")=="ok"
            print("Sidebar followed from A to B during upload; remote bytes when shell reported B and when B appeared:",observed,displayed,"of",SIZE,"verified SHA-256 in A",digest,flush=True)

if __name__=="__main__":
    run_private(exercise,__doc__)
