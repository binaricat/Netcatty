"""Verify the real GTK chooser, clipboard, and downloaded Vault note contents."""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys
import time
from zipfile import ZipFile, ZIP_STORED

from native_x11 import native_window, run_private

HERE = Path(__file__).resolve().parent

@contextmanager
def desktop_portal():
    """Use the desktop's portal service, or stock binaries under a private SDK."""
    prefix = os.environ.get("NETCATTY_PORTAL_PREFIX")
    with ExitStack() as stack:
        if prefix:
            usr = Path(prefix) / "usr"
            os.environ["XDG_DESKTOP_PORTAL_DIR"] = str(usr / "share/xdg-desktop-portal/portals")
            os.environ["XDG_CURRENT_DESKTOP"] = "GTK"
            for program, name in [("xdg-desktop-portal-gtk", "org.freedesktop.impl.portal.desktop.gtk"),
                                  ("xdg-desktop-portal", "org.freedesktop.portal.Desktop")]:
                proc = subprocess.Popen([usr/"libexec"/program], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                stack.callback(proc.terminate)
                subprocess.run(["gdbus", "wait", "--session", "--timeout", "10", name], check=True)
        yield

def picker_id(title):
    result = subprocess.run(["xdotool","search","--onlyvisible","--name","^"+title+"$"], capture_output=True,text=True)
    return result.stdout.splitlines()[-1] if result.returncode == 0 else None

def save(ui, suggested, destination=None, overwrite=None):
    title = "Save File"
    window = ui.wait("real GTK save dialog", lambda: picker_id(title))
    ui.xdo("windowfocus", "--sync", window)
    decision = overwrite or ("save" if destination else "cancel")
    subprocess.run(["/usr/bin/python3",str(HERE/"note-export-chooser.py"),title,suggested,
                    str(destination) if destination else "",decision],check=True,timeout=30)
    ui.wait("save dialog closed", lambda: not picker_id(title))
    ui.xdo("windowfocus", "--sync", ui.window)
    if destination:
        ui.wait("written "+destination.name, destination.is_file)

def exercise(binary,profile):
    seed = json.loads((HERE / "note-export-seed.json").read_text())
    vault = profile/"vault.json"
    def write(notes):
        vault.write_text(json.dumps({"schemaVersion":1,"payload":{
            "notes":notes,"noteGroups":["Ops","Ops/Prod","Empty"],"hosts":[],"keys":[],"snippets":[],"syncedAt":0}}))
    def open_notes(ui, empty=False):
        ui.control("frame","Vaults")
        # Same default sidebar coordinates used by the other Vault X11 labs.
        ui.click(90,350)
        if not empty:
            ui.control("button","Export Notes")
        else:
            time.sleep(.5)
            assert not ui.find("button","Export Notes")
            assert not ui.find("button","Export & Share")
    dest = profile.parent/"outputs"
    dest.mkdir()
    with desktop_portal():
        write(seed)
        with native_window(binary) as ui:
            open_notes(ui)
            def share(item):
                ui.click_control("button","Export & Share")
                ui.click_control("menu item",item)
            share("Copy Markdown Source")
            def clipboard():
                result=subprocess.run(["xclip","-selection","clipboard","-o"],capture_output=True,timeout=4)
                if result.returncode==0: return result.stdout
            assert ui.wait("Markdown OS clipboard",clipboard)==seed[0]["content"].encode()
            def share_focused():
                node=ui.find("button","Export & Share")
                return node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
            ui.wait("Share regained focus",share_focused)
            assert not ui.find("menu item","Copy Markdown Source")
            ui.key("space")
            def focused(label):
                node=ui.find("menu item",label)
                return node and node.get_state_set().contains(ui.atspi.StateType.FOCUSED)
            ui.wait("Space opens the first item",lambda:focused("Export as Markdown (.md)"))
            sizes=[]
            for label in ["Export as Markdown (.md)","Copy Markdown Source","Export All as ZIP Archive"]:
                rect=ui.control("menu item",label).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                sizes.append((rect.width,rect.height))
            assert sizes == [(222, 32)] * 3, sizes
            print("Native share menu item sizes",sizes,flush=True)
            ui.key("End")
            ui.wait("End selects ZIP",lambda:focused("Export All as ZIP Archive"))
            ui.key("Down")
            ui.wait("Down wraps",lambda:focused("Export as Markdown (.md)"))
            ui.key("Escape")
            ui.wait("Escape restores the share button",share_focused)
            ui.key("space")
            ui.wait("reopened share menu",lambda:focused("Export as Markdown (.md)"))
            ui.key("Tab")
            ui.wait("Tab exits the share menu",lambda:ui.find("menu item","Copy Markdown Source") is None)
            share("Export as Markdown (.md)")
            save(ui,"A-udit.md",dest/"renamed.md")
            assert (dest/"renamed.md").read_bytes()==seed[0]["content"].encode()
            share("Export All as ZIP Archive")
            save(ui,"netcatty-notes-all.zip",dest/"all.zip")
            ui.click_control("button","Export Notes")
            save(ui,"netcatty-notes-all.zip",dest/"toolbar.zip")
            ui.click_control("button","Actions for Ops")
            ui.click_control("menu item","Export Folder")
            save(ui,"netcatty-notes-Ops.zip",dest/"group.zip")
            group = ui.control("button","Actions for Ops/Prod")
            rect = group.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(rect.x-24,rect.y+rect.height/2,3)
            ui.click_control("menu item","Export Folder")
            save(ui,"netcatty-notes-Ops-Prod.zip",dest/"nested.zip")
            names=["Ops/Prod/A-udit.md","Ops/Prod/a-UDIT-2.md","空.md"]
            for archive, count in [("all.zip",3),("toolbar.zip",3),("group.zip",2),("nested.zip",2)]:
                with ZipFile(dest/archive) as z:
                    assert z.namelist()==names[:count]
                    assert z.testzip() is None
                    for index,name in enumerate(z.namelist()):
                        assert z.getinfo(name).compress_type==ZIP_STORED
                        assert z.read(name)==seed[index]["content"].encode()
            existing=dest/"existing.md"
            existing.write_bytes(b"KEEP")
            share("Export as Markdown (.md)")
            save(ui,"A-udit.md",existing,"decline")
            assert existing.read_bytes()==b"KEEP"
            share("Export as Markdown (.md)")
            save(ui,"A-udit.md",existing,"accept")
            ui.wait("verified replacement",lambda:existing.read_bytes()==seed[0]["content"].encode())
            files = set(dest.iterdir())
            share("Export as Markdown (.md)")
            save(ui,"A-udit.md")
            assert set(dest.iterdir())==files
            ui.click_control("button","Actions for Empty")
            ui.click_control("menu item","Export Folder")
            time.sleep(.4)
            assert not picker_id("Save File") and set(dest.iterdir())==files
            name="Actions for note 空"
            ui.click_control("button",name)
            ui.click_control("menu item","Export Note")
            save(ui,"空.md",dest/"empty.md")
            assert (dest/"empty.md").read_bytes()==b""
            row=ui.control("button",name).get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.click(row.x-35,row.y+row.height/2,3)
            ui.click_control("menu item","Export Note")
            save(ui,"空.md",dest/"empty-context.md")
            assert (dest/"empty-context.md").read_bytes()==b""
        files = set(dest.iterdir())
        write([])
        with native_window(binary) as ui:
            open_notes(ui, empty=True)
            assert not picker_id("Save File") and set(dest.iterdir())==files
    print("Verified Markdown clipboard and files, two full and two group ZIPs, cancellation and empty exports.")

if __name__=="__main__":
    run_private(exercise,"note-export-x11.py /path/to/netcatty-gpui")
