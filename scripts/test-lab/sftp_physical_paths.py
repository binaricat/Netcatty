"""Check file ownership under parent navigation through a symlink, using disposable files."""
from pathlib import Path
import os
import runpy
import time


def verify(ui, side, base, server, docker, item, start, bounds):
    check_delete=os.environ.get("NETCATTY_SFTP_PHYSICAL_DELETE")=="1"
    # The source and target both contain the same filenames. Only file content distinguishes them.
    origin, target = Path(base)/"path-source", Path(base)/"path-target"
    if side == "left":
        for directory in (origin/"nested", target/"nested", target/"child"):
            directory.mkdir(parents=True, exist_ok=True)
        (origin/"jump").symlink_to("../path-target/child")
        (target/"child"/"inside-link-marker").touch()
        for directory, body in ((origin,"A"),(target,"B")):
            (directory/"shared.txt").write_text(body + "-body")
            (directory/"nested"/"remove-only.txt").write_text(body)
            (directory/(body+"-marker")).touch()
            (directory/"nested"/(body+"-child")).touch()
            if check_delete:
                (directory/"nested"/"deep").mkdir()
                for filename in ("key-only.txt","deep/nested-only.txt"):
                    (directory/"nested"/filename).write_text(body)
        def read(path):
            return path.read_text() if path.exists() else None
    else:
        docker("exec","-u","nctclone",server,"sh","-ec",
               "cd && mkdir -p path-source/nested; "
               "mkdir -p path-target/nested path-target/child; "
               "ln -sfn ../path-target/child path-source/jump; "
               "printf A-body > path-source/shared.txt; printf B-body > path-target/shared.txt; "
               "printf A > path-source/nested/remove-only.txt; printf B > path-target/nested/remove-only.txt; "
               "touch path-target/child/inside-link-marker path-source/A-marker path-target/B-marker path-source/nested/A-child path-target/nested/B-child")
        if check_delete:
            docker("exec","-u","nctclone",server,"sh","-ec",
                   'cd && for dir in path-source path-target; do mkdir -p "$dir/nested/deep"; '
                   'for file in key-only.txt deep/nested-only.txt; do cat "$dir/nested/remove-only.txt" > "$dir/nested/$file"; done; done')
        def read(path):
            result=docker("exec",server,"sh","-c",'if test -f "$1"; then cat "$1"; else echo NOT_FOUND; fi',"sh",str(path))
            return None if result=="NOT_FOUND" else result
    def value(entry):
        return ui.atspi.Text.get_text(entry,0,-1)
    def click(node):
        r=bounds(node);ui.click(r.x+min(40,r.width//2),r.y+r.height//2)
    def type_path(path):
        entry=start(side);ui.type_text(path);ui.wait("typed path",lambda:value(entry)==path)
    def menu(name,action):
        r=bounds(item(name,side));ui.open_menu(r.x+min(40,r.width//2),r.y+r.height//2,action)
        if side == "sidebar" and action == "Delete":
            for char in "del":
                ui.key(char)
            ui.wait("the sidebar context menu selected Delete", lambda:
                ui.control("menu item", "Delete").get_state_set().contains(ui.atspi.StateType.FOCUSED))
            ui.key("Return")
        else:
            ui.click_control("menu item", action)

    alias=str(origin)+"/jump/.."
    for path, marker, other in ((alias,"B-marker","A-marker"),(str(origin),"A-marker","B-marker"),(alias,"B-marker","A-marker")):
        type_path(path);ui.key("Return");item(marker,side)
        assert ui.find("list item",other) is None
    entry=start(side);assert value(entry)==alias;ui.key("Escape")
    menu("shared.txt","Open")
    editor=runpy.run_path(str(Path(__file__).with_name("remote-copy-sftp-editor-x11.py")))
    editor["assert_editor_contents"](ui,"B-body")
    replacement="written-through-"+side
    ui.type_text(replacement);ui.wait("updated draft",lambda:editor["editor_has_text"](ui,replacement,focused=True))
    ui.key("ctrl+s");ui.control("status bar","Saved successfully")
    ui.wait("only target file saved",lambda:read(target/"shared.txt")==replacement)
    assert read(origin/"shared.txt")=="A-body"
    ui.click(25,425);ui.wait("closed document",lambda:not ui.find("button","Find"))
    if side=="right":
        destination=origin/"copy-here"
        docker("exec","-u","nctclone",server,"mkdir",str(destination))
        def copy_to(name,path):
            menu(name,"Copy To...")
            e=ui.control("entry","/target/directory")
            click(e);ui.key("ctrl+a");ui.type_text(str(path))
            ui.wait("typed copy destination",lambda:value(e)==str(path));ui.key("Return")
        copy_to("shared.txt", destination)
        ui.wait("remote physical file copied",lambda:read(destination/"shared.txt")==replacement)
        ui.wait("copy dialog closed",lambda:not ui.find("dialog","Copy To..."))
        assert read(origin/"shared.txt")=="A-body"
        print("right remote copy received B contents in A's separate folder",flush=True)
    type_path("nest")
    item(alias+"/nested",side,"button")
    ui.key("Down");time.sleep(.1);ui.key("Tab")
    entry=ui.control("entry","/path/to/directory")
    ui.wait("completion retained parent component",lambda:value(entry)==alias+"/nested")
    ui.key("Return");item("B-child",side)
    if side != "sidebar" or check_delete:
        menu("remove-only.txt","Delete")
        ui.control("dialog","Delete Item")
        ui.click_control("button","Cancel")
        ui.wait("delete cancelled",lambda:not ui.find("dialog","Delete Item"))
        assert read(target/"nested/remove-only.txt")=="B"
        menu("remove-only.txt","Delete")
        ui.control("dialog","Delete Item")
        ui.click_control("button","Delete")
        ui.wait("only target fixture removed",lambda:read(target/"nested/remove-only.txt") is None)
        ui.wait("delete confirmation closed",lambda:not ui.find("dialog","Delete Item"))
        assert read(origin/"nested/remove-only.txt")=="A"
        print(side,"delete removed B's fixture only",flush=True)
    if check_delete:
        def confirm_selected(relative, label):
            ui.key("Delete")
            ui.control("dialog","Delete Item")
            ui.click_control("button","Delete")
            ui.wait("delete confirmation closed",lambda:not ui.find("dialog","Delete Item"))
            ui.wait("confirmed deletion of selected "+label,lambda:read(target/"nested"/relative) is None)
            assert read(origin/"nested"/relative)=="A"
            print(side,label,"deleted only the displayed B row",flush=True)
        def select(name,role):
            n=item(name,side,role)
            click(n)
            ui.wait("selected "+name,lambda:item(name,side,role).get_state_set().contains(ui.atspi.StateType.SELECTED))
        mode="tree item" if side=="sidebar" else "list item"
        select("key-only.txt",mode)
        confirm_selected("key-only.txt","keyboard")
        if mode=="list item":
            r=bounds(item("deep",side,mode))
            ui.click(r.x+20+26,109)
        select("deep","tree item")
        ui.key("Return")
        select("nested-only.txt","tree item")
        confirm_selected("deep/nested-only.txt","expanded tree keyboard")
        click(item("..",side,"tree item"));ui.key("Delete")
        time.sleep(.3)
        assert not ui.find("dialog","Delete Item")
        item("B-child",side,"tree item")
        assert read(origin/"nested/remove-only.txt")=="A" and read(target/"shared.txt")==replacement
        print(side,"virtual parent did not open delete confirmation",flush=True)
    def up():
        r=bounds(item("..",side));ui.xdo("mousemove","--window",ui.window,r.x+min(40,r.width//2),r.y+r.height//2,
                                        "click","--repeat",2,1)
    up();item("B-marker",side)
    entry=start(side);ui.wait("first Up reached original alias",lambda:value(entry)==alias);ui.key("Escape")
    ui.wait("path input closed before second Up",lambda:not ui.find("entry","/path/to/directory"))
    item("B-marker",side)
    up();item("inside-link-marker",side)
    entry=start(side);assert value(entry)==str(origin)+"/jump";ui.key("Escape")
    print(side,"switched B/A/B, loaded and saved B only, completed the nested alias, went Up to the link",flush=True)
