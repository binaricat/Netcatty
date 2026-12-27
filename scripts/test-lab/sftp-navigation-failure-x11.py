"""Exercise failed directory requests while retaining the last working SFTP tab."""
import json
from pathlib import Path
import runpy
import time

from native_x11 import native_window, run_private

fixture = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
PATH_ENTRY = "/path/to/directory"


def exercise(binary, profile):
    with fixture["openssh"]() as (container, port, _, password):
        docker = fixture["docker"]
        root = "/home/nctclone"
        host = {"id":"retry", "label":"Retry SSH", "hostname":"127.0.0.1", "protocol":"ssh",
                "username":"nctclone","password":password,"authMethod":"password","port":port,"tags":[]}
        (profile/"vault.json").write_text(json.dumps({"schemaVersion":1,"payload":{"hosts":[host],"keys":[],"snippets":[]}}))
        (profile/"settings.json").write_text(json.dumps({"settings":{"terminalSettings":{"verifyHostKeys":False}}}))
        docker("exec","-u","nctclone",container,"sh","-ec",
               "cd && mkdir working locked history && touch proof.txt working/working-proof history/history-proof && chmod 000 locked")
        with native_window(binary) as ui:
            ui.control("entry","Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
            ui.open_menu(440,220,"Open SFTP");ui.click_control("menu item","Open SFTP")
            bounds=lambda n:n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            text=lambda n:ui.atspi.Text.get_text(n,0,-1)
            def node(role,name):
                return next((n for n in ui.elements() if n.get_name()==name and n.get_role_name()==role and bounds(n).x>640),None)
            def hit(n,twice=False):
                b=bounds(n);ui.xdo("mousemove","--window",ui.window,b.x+min(40,b.width//2),b.y+b.height//2,
                                 "click","--repeat",2 if twice else 1,1)
            def edit():
                time.sleep(.3);hit(ui.wait("remote path pencil",lambda:node("button","Edit path")))
                entry=ui.control("entry",PATH_ENTRY)
                ui.wait("path selection",lambda:ui.atspi.Text.get_n_selections(entry)==1)
                return entry
            def directory():
                entry=edit();value=text(entry);ui.key("Escape");ui.wait("input dismissed",lambda:not ui.find("entry",PATH_ENTRY));time.sleep(.2);return value
            def submit(value,choose=False):
                entry=edit();ui.type_text(value);ui.wait("typed path",lambda:text(entry)==value)
                if choose:
                    hit(ui.wait("remote folder option",lambda:node("button",root+"/locked")))
                else:ui.key("Return")
                ui.wait("path submitted",lambda:not ui.find("entry",PATH_ENTRY))
            def wait_file(name):
                return ui.wait("listed "+name,lambda:node("list item",name))
            def return_home():
                if directory()!=root:submit(root)
                wait_file("proof.txt")
            def record(scenario,expected,marker):
                time.sleep(.7);path=directory()
                actual_marker=ui.wait("listing settled",lambda:(True,bool(node("list item",marker))))[1]
                print(scenario,repr(path),marker,actual_marker,flush=True)
                assert (path,actual_marker)==(expected,True),(scenario,path,actual_marker)
            wait_file("proof.txt")
            hit(wait_file("proof.txt"))
            submit(root+"/missing");record("typed missing",root,"proof.txt")
            assert wait_file("proof.txt").get_state_set().contains(ui.atspi.StateType.SELECTED)
            docker("exec",container,"touch",root+"/appeared-on-retry")
            hit(ui.wait("confirmed directory Retry",lambda:node("button","Retry")))
            wait_file("appeared-on-retry")
            assert directory()==root
            print("Retry refreshed the confirmed directory, retaining its selected file.",flush=True)
            submit("locked",choose=True);record("inaccessible candidate",root,"proof.txt");return_home()
            hit(wait_file("locked"),True);record("inaccessible folder double-click",root,"proof.txt");return_home()
            submit(root+"/history");wait_file("history-proof")
            submit(root+"/working");wait_file("working-proof")
            docker("exec",container,"chmod","000",root+"/history")
            # The first toolbar row starts at the remote list's left edge; Back and Forward precede the breadcrumb.
            def nav(forward):
                r=bounds(wait_file("working-proof" if not forward else "history-proof"))
                ui.click(r.x+(47 if forward else 20),79)
            nav(False);record("history back",root+"/working","working-proof")
            docker("exec",container,"chmod","755",root+"/history")
            if directory()!=root+"/working":submit(root+"/working")
            nav(False);wait_file("history-proof")
            docker("exec",container,"chmod","000",root+"/working")
            nav(True);record("history forward",root+"/history","history-proof")
            docker("exec",container,"chmod","755",root+"/working")
            submit(root+"/working");wait_file("working-proof")
            # Changing only the denied directory lets the user retry with the original live channel.
            docker("exec",container,"chmod","755",root+"/locked")
            docker("exec",container,"touch",root+"/locked/unlocked-proof")
            submit(root+"/locked");wait_file("unlocked-proof")
            sessions=docker("exec",container,"cat","/tmp/remote-copy-sshd.log")
            assert sum("subsystem 'sftp'" in line for line in sessions.splitlines())==1
            print("Retry loaded the fixed directory through the original subsystem.",flush=True)
            processes=docker("exec",container,"ps","-eo","pid=,comm=")
            pids=[line.split()[0] for line in processes.splitlines() if line.split()[-1]=="sftp-server"]
            assert len(pids)==1, pids
            docker("exec",container,"kill","-TERM",*pids)
            submit(root+"/missing-after-disconnect")
            record("subsystem disconnected",root+"/locked","unlocked-proof")
            docker("exec",container,"touch",root+"/locked/reopened-proof")
            ui.click(16,22);ui.control("entry","Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
            ui.open_menu(440,220,"Open SFTP");ui.click_control("menu item","Open SFTP")
            wait_file("reopened-proof")
            assert directory()==root+"/locked"
            sessions=docker("exec",container,"cat","/tmp/remote-copy-sshd.log")
            assert sum("subsystem 'sftp'" in line for line in sessions.splitlines())==2
            print("A second subsystem connected to the same saved endpoint and confirmed directory.",flush=True)



if __name__=="__main__":
    run_private(exercise,__doc__)
