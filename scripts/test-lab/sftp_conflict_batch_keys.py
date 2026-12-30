"""Check per-item focus when one SFTP selection has file and directory conflicts."""
from pathlib import Path
import time


def seed(local, remote):
    for name, source, existing in (
        ("first-proof.txt","first source","first-existing"),
        ("second-proof.txt","second source","second-existing"),
    ):
        local["batch-source/"+name]=source
        remote["batch-target/"+name]=existing
    local["batch-source/folder-proof/source-child"]="source child"
    remote["batch-target/folder-proof/target-child"]="target-child"
    remote["batch-target/readable-marker"]="remote marker"


def verify(ui, locate, click_row, docker, container):
    click_row("batch-source","list item",True)
    click_row("batch-target","list item",False)
    def select(name, left):
        row=locate(name,"list item",left)
        ui.click(row.x+min(80,row.width//2),row.y+row.height//2)
    select("first-proof.txt",True)
    ui.key("ctrl+a");ui.key("ctrl+c")
    select("readable-marker",False)
    ui.key("ctrl+v")
    root=Path("/home/nctclone/batch-target")
    def remote(name):
        return docker("exec",container,"sh","-c",'test ! -f "$1" || cat "$1"',"sh",str(root/name)).strip()
    def focus():
        for node in ui.elements():
            if node.get_state_set().contains(ui.atspi.StateType.FOCUSED):
                if node.get_role_name() in ("check box","checkbox"):
                    return "Apply to all"
                return node.get_name()
    def check_boxes():
        return [n for n in ui.elements() if n.get_role_name() in ("check box","checkbox")]
    preferred_items=[]
    seen=set()
    for index in range(3):
        ui.control("button","Duplicate")
        def next_title():
            for n in ui.elements():
                title=n.get_name()
                if n.get_role_name()=="dialog" and "already exists" in title and title not in seen:
                    return title
        title=ui.wait("fresh conflict identity",next_title)
        seen.add(title)
        directory="folder-proof" in title
        preferred="Merge" if directory else "Replace"
        preferred_items.append(preferred)
        ui.wait("preferred focus on conflict "+str(index),lambda:focus()==preferred)
        cycle=["Stop","Skip","Duplicate","Merge","Replace","Close"] if directory else [
            "Apply to all","Stop","Skip","Duplicate","Replace","Close"]
        pos=cycle.index(preferred)
        for step in (1,-1):
            for _ in cycle:
                pos=(pos+step)%len(cycle)
                ui.key("Tab" if step==1 else "shift+Tab")
                ui.wait("focused "+cycle[pos],lambda:focus()==cycle[pos])
        print(index,preferred,"Tab/Shift+Tab",cycle,flush=True)
        if directory:
            ui.key("Return")
        else:
            option=ui.wait("group checkbox",lambda:next(iter(check_boxes()),None))
            assert not option.get_state_set().contains(ui.atspi.StateType.CHECKED)
            ui.key("Tab");ui.key("Tab")
            ui.wait("group option focused",lambda:focus()=="Apply to all")
            ui.key("space")
            ui.wait("group checked",lambda:any(n.get_state_set().contains(ui.atspi.StateType.CHECKED) for n in check_boxes()))
            ui.key("space")
            ui.wait("group unchecked",lambda:not any(n.get_state_set().contains(ui.atspi.StateType.CHECKED) for n in check_boxes()))
            ui.key("Escape")
        time.sleep(.65)
    assert sorted(preferred_items)==["Merge","Replace","Replace"],preferred_items
    ui.wait("directory merge copied source child",lambda:remote("folder-proof/source-child")=="source child")
    assert remote("folder-proof/target-child")=="target-child"
    assert remote("first-proof.txt")=="first-existing"
    assert remote("second-proof.txt")=="second-existing"
    print("both file destinations kept original bytes; directory kept both children",flush=True)
