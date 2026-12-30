"""Exercise Notes IDs, delete confirmations and legacy profile repair on X11."""
import json
import os
from pathlib import Path
import time
from uuid import UUID
from native_x11 import native_window, run_private

def exercise(binary, profile):
    vault = profile / "vault.json"
    host = {"id": "local", "label": "Notes test PTY", "hostname": "localhost",
            "protocol": "local", "localShell": "/bin/sh", "username": "", "tags": [], "os": "linux"}

    def contents():
        return json.loads(vault.read_text())["payload"]

    def seed():
        return [{"id": i, "title": t, "content": b, "createdAt": 10+k,
                 "updatedAt": 20+k, "order": k, **extra} for k,(i,t,b,extra) in enumerate([
            ("note-3","Original","first\r\n中文",{"group":"Ops/Prod","linkedHostIds":["local"]}),
            ("note-copy-3","Second","second",{"group":"Ops/Prod"}),
            ("remove-me","Removed","third",{}),
        ])]

    def write(notes):
        vault.write_text(json.dumps({"schemaVersion":1,"futureRoot":{"untouched":True},"payload":{
            "hosts":[host],"keys":[],"snippets":[],"notes":notes,"noteGroups":["Ops","Ops/Prod","Empty"],
            "syncedAt":0,"otherFutureField":[1,2]}}))

    def open_ui(ui, sidebar):
        ui.control("frame","Vaults")
        if not sidebar:
            ready = lambda: ui.find("button", "New Note") or ui.find("entry", "Find a host or ssh user@hostname / ssh -p 2222 user@hostname...")
            ui.wait("Vault ready", ready)
            if not ui.find("button", "New Note"):
                ui.click_control("button", "Notes")
        else:
            ui.key("ctrl+j")
            query=ui.control("entry","Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("target query",lambda:ui.atspi.Text.get_text(query,0,-1)==host["label"])
            ui.key("Return")
            ui.control("frame",host["label"])
            ui.wait("connected PTY",ui.pty_masters)
            ui.click(570,390)
            marker=profile/"pts"
            ui.type_text("tty > "+str(marker))
            ui.key("Return")
            ui.wait("PTY marker",marker.is_file)
            assert marker.read_text().startswith("/dev/pts/")
            log=ui.control("toggle button","Start session log").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(log.x+38,log.y+12)
            lib=ui.control("button","Library").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(lib.x+191,lib.y-24)
            time.sleep(.2)
            ui.click(lib.x+161,lib.y+12)
        ui.control("button","New Note")

    if os.environ.get("NETCATTY_NOTES_FIRST_SAVE") == "1":
        from notes_first_save import verify_first_records
        verify_first_records(binary, vault, host, open_ui)
        return

    legacy=seed()
    legacy[1]["id"]=legacy[2]["id"]=legacy[0]["id"]
    legacy[1].update({"linkedHostIds":["external-2"],"future":{"b":2}})
    legacy[2].update({"linkedHostIds":["external-3"],"future":{"c":3}})
    write(legacy)
    with native_window(binary) as ui:
        open_ui(ui,False)
        repaired=contents()["notes"]
        assert len(set(n["id"] for n in repaired))==3 and repaired[0]["id"]==legacy[0]["id"]
        for i,row in enumerate(repaired):
            if i: assert UUID(row["id"]).version==4
            assert {**row,"id":legacy[i]["id"]}==legacy[i]
            ui.control("button","Actions for note "+row["title"])
        raw=json.loads(vault.read_text())
        assert raw["futureRoot"]=={"untouched":True} and raw["payload"]["otherFutureField"]==[1,2]
    with native_window(binary) as ui:
        open_ui(ui,False)
        assert contents()["notes"]==repaired
    print("Three duplicate IDs repaired on disk exactly once; original ID, links, order, bodies and future JSON fields retained.",flush=True)

    for sidebar in (False,True):
        write(seed())
        with native_window(binary) as ui:
            open_ui(ui,sidebar)
            def show_tree():
                if sidebar:
                    ui.click_control("button","Back")
                    ui.control("button","Export Notes")
            def row(title,action,button=1):
                control=ui.control("button","Actions for note "+title)
                if button==1:
                    ui.click_control("button","Actions for note "+title)
                else:
                    rect=control.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(rect.x-32,rect.y+rect.height/2,3)
                ui.click_control("menu item",action)
            unchanged=vault.read_bytes()
            if not sidebar:
                ui.click_control("button","Delete")
                ui.control("dialog",'Delete "Original"?')
                ui.click_control("button","Cancel")
                assert vault.read_bytes()==unchanged
            def focused(button):
                control=ui.find("button",button)
                return control and control.get_state_set().contains(ui.atspi.StateType.FOCUSED)
            def focus_cycle():
                ui.wait("Cancel receives initial focus",lambda:focused("Cancel"))
                for key,label in [("Tab","Delete"),("Tab","Close"),("Tab","Cancel"),("shift+Tab","Close")]:
                    ui.key(key)
                    ui.wait("focused dialog "+label,lambda:focused(label))
            row("Removed","Delete",3)
            ui.control("dialog",'Delete "Removed"?')
            assert vault.read_bytes()==unchanged
            focus_cycle()
            ui.key("Escape")
            ui.wait("Escape closed delete confirmation",lambda:not ui.find("dialog",'Delete "Removed"?'))
            assert vault.read_bytes()==unchanged
            row("Removed","Delete")
            ui.wait("Cancel initially",lambda:focused("Cancel"))
            ui.key("Tab")
            ui.wait("Delete focused",lambda:focused("Delete"))
            ui.key("Return")
            ui.wait("single deletion persisted",lambda:len(contents()["notes"])==2)
            ui.click_control("button","New Note")
            ui.wait("new UUID persisted",lambda:len(contents()["notes"])==3)
            notes=contents()["notes"]
            fresh=next(n for n in notes if n["id"] not in {"note-3","note-copy-3"})
            assert UUID(fresh["id"]).version==4 and not fresh["title"] and not fresh["content"] and not fresh.get("tags")
            show_tree()
            row("Original","Copy")
            ui.wait("copy persisted",lambda:len(contents()["notes"])==4)
            records=contents()["notes"]
            src=next(n for n in records if n["id"]=="note-3")
            duplicate=next(n for n in records if n["title"]=="Original (Copy)")
            assert UUID(duplicate["id"]).version==4 and len({n["id"] for n in records})==4
            for key in ("content","group","linkedHostIds"): assert duplicate[key]==src[key]
            assert duplicate["order"]>fresh["order"]
            if sidebar:
                # This is the New Note button in the open editor rather than the tree toolbar.
                ui.control("button","Back")
                ui.click_control("button","New Note")
                ui.wait("editor created another blank note",lambda:len(contents()["notes"])==5)
                previous_ids={n["id"] for n in records}
                records=contents()["notes"]
                editor_note=next(n for n in records if n["id"] not in previous_ids)
                assert UUID(editor_note["id"]).version==4 and editor_note.get("group")==duplicate.get("group")
                assert not any(editor_note.get(k) for k in ("title","content","tags","linkedHostIds"))
            show_tree()
            def folder():
                ui.click_control("button","Actions for Ops")
                ui.click_control("menu item","Delete")
                ui.control("dialog",'Delete "Ops"?')
            before=contents()
            folder();ui.click_control("button","Cancel")
            assert contents()==before
            folder();ui.click_control("button","Delete")
            ui.wait("folder subtree removed",lambda:contents()["noteGroups"]==["Empty"])
            stored=contents()["notes"]
            assert [n["id"] for n in stored]==[n["id"] for n in records]
            for n,old in zip(stored,records):
                assert not n.get("group") and n["content"]==old["content"] and n.get("linkedHostIds")==old.get("linkedHostIds")
        print(("Terminal sidebar" if sidebar else "Full Vault"),"created and copied independent UUIDs, honored Cancel/Escape, ungrouped all descendants without deleting notes.",flush=True)

    # Two independent windows with one profile reproduce changes arriving after
    # the first window opened its confirmation. Every note write is a UI action.
    def raise_window(ui):
        ui.xdo("windowraise",ui.window)
        ui.xdo("windowfocus","--sync",ui.window)

    def edit_body(ui,text):
        ui.click_control("button","Preview Mode")
        def entry():
            node=ui.find("entry","Write Markdown notes for this host...")
            if node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED): return node
            if node:
                r=node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.click(r.x+15,r.y+10)
        ui.wait("editable Markdown",entry)
        ui.key("ctrl+a")
        ui.type_text(text)
        ui.wait("other window wrote body",lambda:any(n["content"]==text for n in contents()["notes"]))

    def open_original(ui):
        a=ui.control("button","Actions for note Original").get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(a.x-35,a.y+a.height/2)
        ui.control("button","Export & Share")

    def confirm_by_mouse(ui,title):
        dialog=ui.control("dialog",title)
        def confirm_button():
            nodes=[dialog]
            while nodes:
                node=nodes.pop()
                if node.get_role_name()=="button" and node.get_name()=="Delete": return node
                nodes.extend(ui.children(node))
        button=ui.wait("dialog Delete button",confirm_button)
        rect=button.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
        ui.click(rect.x+rect.width/2,rect.y+rect.height/2)

    parent_profile=profile
    for folder_removal in (True,False):
        profile=parent_profile/("concurrent-folder" if folder_removal else "concurrent-note")
        profile.mkdir()
        os.environ["NETCATTY_UI_TEST_PROFILE"]=str(profile)
        vault=profile/"vault.json"
        write(seed())
        marker=profile/"pts"
        if marker.exists(): marker.unlink()
        with native_window(binary) as first:
            open_ui(first,False)
            with native_window(binary) as second:
                open_ui(second,True)
                raise_window(first)
                if folder_removal:
                    first.click_control("button","Actions for Ops")
                    first.click_control("menu item","Delete")
                    title='Delete "Ops"?'
                else:
                    first.click_control("button","Delete")
                    title='Delete "Original"?'
                first.control("dialog",title)
                raise_window(second)
                open_original(second)
                body="Other window saved a new body while confirmation was open"
                edit_body(second,body)
                second.click_control("button","Back")
                if folder_removal:
                    second.click_control("button","Actions for note Original")
                    second.click_control("menu item","Copy")
                    second.wait("other window created nested note",lambda:len(contents()["notes"])==4)
                # Additional fields from a newer Vault schema must survive the
                # confirmation. Seed them after the independent writer commits.
                raw=json.loads(vault.read_text())
                raw["futureRoot"]={"version":3}
                raw["payload"]["hosts"][0]["futureMetadata"]={"country":"fixture"}
                raw["payload"]["notes"][1]["futureMetadata"]="other note"
                vault.write_text(json.dumps(raw))
                raise_window(first)
                first.control("dialog",title)
                # The note header also has a Delete button. Use the control inside the dialog.
                confirm_by_mouse(first,title)
                first.wait("confirmation closed",lambda:not first.find("dialog",title))
                after=json.loads(vault.read_text())
                assert after["futureRoot"]==raw["futureRoot"] and after["payload"]["hosts"]==raw["payload"]["hosts"]
                rows=after["payload"]["notes"]
                assert len(rows)==len(raw["payload"]["notes"])
                for n,old in zip(rows,raw["payload"]["notes"]):
                    expected=dict(old)
                    if folder_removal: expected.pop("group",None)
                    assert n==expected,(n,expected)
                expected_groups=["Empty"] if folder_removal else raw["payload"]["noteGroups"]
                assert after["payload"]["noteGroups"]==expected_groups
        print("A concurrent "+("nested copy and folder removal" if folder_removal else "edit and single deletion")+
              " preserved the newer body, each note, all links, and unrelated raw fields.",flush=True)

    profile=parent_profile/"failed-delete"
    profile.mkdir()
    os.environ["NETCATTY_UI_TEST_PROFILE"]=str(profile)
    vault=profile/"vault.json"
    write(seed())
    with native_window(binary) as ui:
        open_ui(ui,False)
        ui.click_control("button","Delete")
        ui.control("dialog",'Delete "Original"?')
        saved=vault.with_suffix(".bak")
        vault.rename(saved)
        vault.mkdir()
        try:
            confirm_by_mouse(ui,'Delete "Original"?')
            ui.wait("failed deletion surfaced",lambda:any("Could not delete" in (n.get_name() or "") for n in ui.elements()))
            assert ui.find("dialog",'Delete "Original"?')
        finally:
            vault.rmdir()
            saved.rename(vault)
        ui.click_control("button","Cancel")
        assert contents()["notes"]==seed()
    print("A failed Vault write left the note and confirmation intact; Cancel preserved the restored file.",flush=True)

if __name__=="__main__":run_private(exercise,"note-mutations-x11.py /path/to/netcatty-gpui")
