"""Operate the stock GTK file chooser and its overwrite confirmation through X11/AT-SPI."""
from pathlib import Path
import os
import signal
import subprocess
import sys
import time

import gi
gi.require_version("Atspi","2.0")
from gi.repository import Atspi, GLib

def wait(description, read):
    limit = time.monotonic() + 12
    while time.monotonic() < limit:
        try:
            value = read()
            if value:
                return value
        except GLib.Error:
            pass
        time.sleep(.06)
    raise AssertionError("GTK: " + description)

def nodes(node):
    yield node
    node.clear_cache()
    for i in range(node.get_child_count()):
        child=node.get_child_at_index(i)
        if child:
            yield from nodes(child)

def showing(node):
    return node.get_state_set().contains(Atspi.StateType.SHOWING)

def find(root, role, name):
    roles = ("button", "push button") if role == "button" else (role,)
    return next((n for n in nodes(root) if n.get_role_name() in roles and n.get_name()==name and showing(n)),None)

def gtk_title(title):
    return find(Atspi.get_desktop(0),"file chooser",title)

def xdo(*parts):
    subprocess.run(["xdotool",*map(str,parts)],check=True)

def click(node):
    r=node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
    assert r.width>0 and r.height>0 and r.x>=0 and r.y>=0
    xdo("mousemove",r.x+r.width//2,r.y+r.height//2,"click",1)

def activate(button):
    assert button.get_action_iface().do_action(0), button.get_name()


def deny_after_selection(chooser, suggested, destination, owner):
    """Let GTK accept a writable path before producing a real write error in GPUI."""
    parent = destination.parent
    parent.mkdir()
    entry = wait(
        "suggested filename for permission probe",
        lambda: next(
            (
                node for node in nodes(chooser)
                if node.get_role_name() in ("entry", "text")
                and node.get_text_iface()
                and Atspi.Text.get_text(node, 0, -1) == suggested
            ),
            None,
        ),
    )
    entry.get_component_iface().grab_focus()
    assert Atspi.EditableText.set_text_contents(entry, str(destination))
    button = wait(
        "Save enabled before removing write access",
        lambda: (node := find(chooser, "button", "Save"))
        and node.get_state_set().contains(Atspi.StateType.SENSITIVE)
        and node,
    )
    os.kill(owner, signal.SIGSTOP)
    try:
        activate(button)

        def chooser_closed():
            try:
                state = chooser.get_state_set()
                return state.contains(Atspi.StateType.DEFUNCT) or not state.contains(
                    Atspi.StateType.SHOWING
                )
            except GLib.Error:
                return True

        wait("GTK accepted the permission probe path", chooser_closed)
        parent.chmod(0o500)
    finally:
        os.kill(owner, signal.SIGCONT)


def operate(title, suggested, dest, decision, set_filename=False):
    chooser=wait("save dialog "+title,lambda:gtk_title(title))
    def filename():
        for n in nodes(chooser):
            if n.get_role_name() in ("entry","text") and n.get_text_iface() and showing(n):
                if Atspi.Text.get_text(n,0,-1)==suggested:
                    return n
    entry=wait("suggested filename "+suggested,filename)
    if decision=="cancel":
        activate(wait("Cancel",lambda:find(chooser,"button","Cancel")))
    else:
        if set_filename:
            # Repeated GTK modals can retain accelerator focus from the previous dialog.
            entry.get_component_iface().grab_focus()
            assert Atspi.EditableText.set_text_contents(entry,dest)
        else:
            click(entry)
            xdo("key","ctrl+a")
            xdo("type","--",dest)
        wait("entered path",lambda:Atspi.Text.get_text(entry,0,-1)==dest)
        # The Save button may be temporarily insensitive while GTK resolves an
        # absolute path. Its own accessibility action avoids clicking through an
        # open filename-completion popover and sends the button's activation.
        def activate_save():
            button=find(chooser,"button","Save")
            if button and button.get_state_set().contains(Atspi.StateType.SENSITIVE):
                return button.get_action_iface().do_action(0)
        wait("Save enabled",activate_save)
        if decision in ("accept","decline"):
            def replace():
                return find(Atspi.get_desktop(0),"button","Replace")
            button=wait("explicit Replace confirmation",replace)
            assert Path(dest).read_bytes()==b"KEEP"
            if decision=="accept":
                activate(button)
            else:
                parent=button.get_parent()
                while parent and not find(parent,"button","Cancel"):
                    parent=parent.get_parent()
                assert parent is not None
                activate(find(parent,"button","Cancel"))
                wait("Replace prompt dismissed",lambda:replace() is None)
                def cancel_original():
                    button=find(chooser,"button","Cancel")
                    return button and button.get_state_set().contains(Atspi.StateType.SENSITIVE) and button.get_action_iface().do_action(0)
                wait("Cancel original picker",cancel_original)
    wait("file chooser closed",lambda:gtk_title(title) is None)

if __name__=="__main__":
    operate(*sys.argv[1:])
