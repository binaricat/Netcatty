"""Linux X11 checks for SFTP parent navigation, channel recovery and same-host transfers."""
import hashlib
import json
import os
from pathlib import Path
import time

VAULT_SEARCH = "Find a host or ssh user@hostname / ssh -p 2222 user@hostname..."


def parent_navigation(ui, locate, click_row, docker, container, home, local, remote):
    pref = os.environ.get("NETCATTY_SFTP_DOUBLE_CLICK", "transfer")

    def selected(name, left, role="list item"):
        for node in ui.elements():
            if node.get_name() != name or node.get_role_name() != role:
                continue
            rect = node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            if rect.width and (rect.x + rect.width // 2 < 640) == left:
                return node.get_state_set().contains(ui.atspi.StateType.SELECTED)
        return None

    for left, prefix in [(True, "local"), (False, "remote")]:
        folder = prefix + "-folder"
        child = "local-tree-up.txt" if left else "remote-tree-down.txt"
        click_row(folder, "list item", left)
        child_row = locate(child, "list item", left)
        ui.click(child_row.x + 50, child_row.y + child_row.height // 2)
        ui.key("Up")
        ui.wait(f"{prefix} List arrow skips parent", lambda: selected(child, left) and selected("..", left) is False)
        parent = locate("..", "list item", left)
        ui.click(parent.x + 50, parent.y + parent.height // 2)
        ui.wait(f"{prefix} List parent leaves selection", lambda: selected(child, left) and selected("..", left) is False)
        ui.key("ctrl+a")
        ui.wait(f"{prefix} List select all skips parent", lambda: selected(child, left) and selected("..", left) is False)
        time.sleep(.55)
        click_row("..", "list item", left)
        locate(folder, "list item", left)
        click_row(folder, "list item", left)
        r = locate(child, "list item", left)
        ui.click(r.x+20+26,109)
        child_row = locate(child, "tree item", left)
        ui.click(child_row.x + 50, child_row.y + child_row.height // 2)
        ui.wait(f"{prefix} selects Tree child", lambda: selected(child, left, "tree item"))
        parent = locate("..", "tree item", left)
        ui.xdo("keydown", "Control_L")
        try:
            ui.click(parent.x + 50, parent.y + parent.height // 2)
        finally:
            ui.xdo("keyup", "Control_L")
        time.sleep(.15)
        assert selected(child, left, "tree item") and not selected("..", left, "tree item")
        print(prefix, "Ctrl-click parent preserved child selection", flush=True)
        time.sleep(.55)
        ui.click(parent.x + 50, parent.y + parent.height // 2)
        ui.wait(f"{prefix} Tree parent clears selection", lambda:
                selected(child, left, "tree item") is False and selected("..", left, "tree item") is False)
        ui.key("Up")
        ui.wait(f"{prefix} Tree arrow skips parent", lambda: selected(child, left, "tree item"))
        time.sleep(.55)
        click_row("..", "tree item", left)
        locate(folder, "tree item", left)
        print(prefix, "List and Tree exclude the parent from selection; double click navigates up;", pref, flush=True)
        # Activate the first breadcrumb (/) to avoid depending on virtualization
        # of large intermediate local directories such as /tmp.
        r = locate(folder, "tree item", left)
        ui.click(r.x+84, 79)
        locate("etc", "tree item", left)
        def has_parent():
            return any(n.get_name()==".." and n.get_role_name() in ("tree item","list item")
                  and (r:=n.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)).width
                  and (r.x+r.width//2 < 640)==left for n in ui.elements())
        assert not has_parent()
        r = locate("etc", "tree item", left)
        ui.click(r.x+20+26,109)
        locate("etc", "list item", left)
        assert not has_parent()
        print(prefix, "root has no virtual parent in either mode",flush=True)
    for rel, value in local.items():
        assert (home/rel).read_text()==value
    for rel,value in remote.items():
        assert docker("exec",container,"cat","/home/nctclone/"+rel)==value.strip()
    assert not (home/"remote-folder").exists()
    docker("exec",container,"test","!","-e","/home/nctclone/local-folder")
    print("Virtual parents left both source trees intact.",flush=True)


def reopen_channel(ui, locate, click_row, docker, container, home, local):
    def vault_open():
        ui.click(16,22)
        ui.control("entry", VAULT_SEARCH)
        ui.open_menu(440,220,"Open SFTP")
        ui.click_control("menu item","Open SFTP")
    def channels():
        return [line for line in docker("exec",container,"cat","/tmp/remote-copy-sshd.log").splitlines()
                if "subsystem 'sftp'" in line]
    click_row("remote-folder","list item",False)
    locate("remote-tree-down.txt","list item",False)
    vault_open()
    locate("remote-tree-down.txt","list item",False)
    assert len(channels())==1
    print("Healthy Vault reopen kept nested directory and original channel.",flush=True)
    processes=docker("exec",container,"ps","-eo","pid=,comm=")
    pid=next(row.split()[0] for row in processes.splitlines() if row.split()[-1]=="sftp-server")
    docker("exec",container,"kill","-TERM",pid)
    def destination_absent():
        docker("exec",container,"sh","-eu","-c","test ! -e /home/nctclone/remote-folder/local-list-up.txt && test ! -e /home/nctclone/remote-folder/local-folder")
    def notices():
        return [(n.get_role_name(),n.get_name()) for n in ui.elements() if n.get_role_name() in ("alert","status bar") and n.get_name()]
    for name in ["local-list-up.txt","local-folder"]:
        r=locate(name,"list item",True)
        x,y=r.x+70,r.y+r.height//2
        ui.click(x,y)
        ui.open_menu(x,y,"Upload to Other Pane")
        ui.click_control("menu item","Upload to Other Pane")
        time.sleep(1)
        print("Disconnected target, requested single selection",name,"status",notices(),flush=True)
        destination_absent()
    assert all((home/key).read_text()==v for key,v in local.items())
    print("Server destination unchanged; original local file and directory contents preserved.",flush=True)
    vault_open()
    ui.wait("same Vault host opened fresh SFTP",lambda:len(channels())==2)
    click_row("local-list-up.txt","list item",True)
    expected=hashlib.sha256(local["local-list-up.txt"].encode()).hexdigest()
    result="/home/nctclone/remote-folder/local-list-up.txt"
    ui.wait("upload in original nested directory after reconnect",
            lambda: docker("exec",container,"sh","-c",'test ! -f "$1" || sha256sum "$1"',"sh",result).split()[:1]==[expected])
    locate("remote-tree-down.txt","list item",False)
    assert (home/"local-list-up.txt").read_text()==local["local-list-up.txt"]
    print("Vault reconnect opened a second subsystem and transfer preserved file bytes.",flush=True)


def same_host(ui, locate, click_row, docker, container, host, remote):
    # Add the saved SSH host to the left pane, keeping the same remote in the right.
    ui.click(594,51)
    picker=ui.control("entry","Search SSH hosts...")
    r=picker.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
    ui.click(r.x+10,r.y+r.height//2)
    ui.type_text(host["label"])
    ui.wait("filtered picker text",lambda:ui.atspi.Text.get_text(picker,0,-1)==host["label"])
    time.sleep(.35)
    ui.key("Down")
    ui.key("Return")
    time.sleep(.6)
    locate("remote-folder","list item",True)
    click_row("remote-folder","list item",True)
    click_row("remote-tree-down.txt","list item",True)
    ui.wait("same endpoint copied with independent pane directories",lambda:
          docker("exec",container,"sh","-c",'test ! -f "$1" || sha256sum "$1"',"sh",
                 "/home/nctclone/remote-tree-down.txt").split()[:1] ==
          [hashlib.sha256(remote["remote-folder/remote-tree-down.txt"].encode()).hexdigest()])
    assert docker("exec",container,"cat","/home/nctclone/remote-folder/remote-tree-down.txt")==remote["remote-folder/remote-tree-down.txt"].strip()
    print("Same SSH endpoint source and destination: nested file copied, original preserved.",flush=True)
    r=locate("dir-payload","list item",True)
    ui.click(r.x+70,r.y+r.height//2)
    ui.open_menu(r.x+70,r.y+r.height//2,"Download to Other Pane")
    ui.click_control("menu item","Download to Other Pane")
    def exact(path,expected):
        value=docker("exec",container,"sh","-c",'test ! -f "$1" || sha256sum "$1"',"sh",path)
        return value.split()[:1]==[hashlib.sha256(expected.encode()).hexdigest()]
    directory_content=remote["remote-folder/dir-payload/proof.txt"]
    ui.wait("same host selected directory copied",
            lambda:exact("/home/nctclone/dir-payload/proof.txt",directory_content))
    assert exact("/home/nctclone/remote-folder/dir-payload/proof.txt",directory_content)
    click_row("remote-list-down.txt","list item",False)
    ui.wait("same host source/destination reversed",lambda:exact(
        "/home/nctclone/remote-folder/remote-list-down.txt",remote["remote-list-down.txt"]))
    print("Same host selected directory copy and reverse file copy preserved exact bytes.",flush=True)

def edited_port(ui, locate, docker, openssh, first, old_port, password, profile):
    with openssh() as (second, new_port, _, _):
        docker("exec", "-i", second, "chpasswd", input=f"nctclone:{password}\n")
        docker("exec", "-u", "nctclone", second, "touch", "/home/nctclone/new-endpoint.txt")
        locate("remote-list-down.txt", "list item", False)
        ui.click(16, 22)
        ui.control("entry", VAULT_SEARCH)
        ui.open_menu(440, 220, "Open SFTP")
        ui.click_control("menu item", "Edit")

        def port_field():
            return next((node for node in ui.elements()
                         if node.get_role_name() == "entry" and node.get_text_iface()
                         and ui.atspi.Text.get_text(node, 0, -1) == str(old_port)), None)

        field = ui.wait("old SSH port in saved host editor", port_field)
        r = field.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(r.x + 8, r.y + r.height // 2)
        ui.key("ctrl+a")
        ui.type_text(str(new_port))
        ui.click(1068, 770)
        vault = profile / "vault.json"
        ui.wait("new port saved to Vault", lambda:
                json.loads(vault.read_text())["payload"]["hosts"][0]["port"] == new_port)
        ui.open_menu(440, 220, "Open SFTP")
        ui.click_control("menu item", "Open SFTP")
        locate("new-endpoint.txt", "list item", False)
        ui.click(675, 51)
        locate("remote-list-down.txt", "list item", False)
        for host in (first, second):
            log = docker("exec", host, "cat", "/tmp/remote-copy-sshd.log")
            assert sum("subsystem 'sftp'" in line for line in log.splitlines()) == 1
        print("Saved a new port, opened its SFTP directory and switched back to the original endpoint.", flush=True)
