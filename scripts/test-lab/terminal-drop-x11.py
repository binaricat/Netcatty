"""Drag real files from a GTK source into a live Netcatty SSH terminal."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import runpy
import shlex
import subprocess
import sys

from native_x11 import native_window, run_private


def drag_source(paths):
    import gi

    gi.require_version("Gtk", "3.0")
    gi.require_version("Gdk", "3.0")
    gi.require_version("GdkX11", "3.0")
    from gi.repository import Gdk, GdkX11, Gtk

    window = Gtk.Window(title="Netcatty external file fixture")
    window.set_default_size(150, 75)
    source = Gtk.Button(label="Drag file selection")
    window.add(source)
    source.drag_source_set(Gdk.ModifierType.BUTTON1_MASK,
                           [Gtk.TargetEntry.new("text/uri-list", 0, 0)], Gdk.DragAction.COPY)
    uris = [Path(path).resolve().as_uri() for path in paths]
    def file_selection(_, _context, selection, _info, _time):
        selection.set_uris(uris)
        print("GTK provided file URIs", file=sys.stderr, flush=True)

    source.connect("drag-begin", lambda *_: print("GTK drag began", file=sys.stderr, flush=True))
    source.connect("drag-data-get", file_selection)
    source.connect("drag-failed", lambda _, _context, result:
                   (print(f"GTK drag failed: {result}", file=sys.stderr, flush=True) or False))
    window.show_all()
    window.move(1250, 920)
    assert isinstance(window.get_window(), GdkX11.X11Window)
    print(window.get_window().get_xid(), flush=True)
    Gtk.main()


@contextmanager
def drag_window(paths):
    process = subprocess.Popen([sys.executable, __file__, "--drag-source", *map(str, paths)],
                               stdout=subprocess.PIPE, text=True)
    try:
        yield int(process.stdout.readline())
    finally:
        process.terminate()
        process.wait(timeout=5)


@contextmanager
def drop_paths(ui, paths, x, y):
    with drag_window(paths) as source_xid:
        ui.xdo("windowraise", source_xid,
               "mousemove", "--window", source_xid, 25, 25, "mousedown", 1, "sleep", ".2",
               "mousemove", "--window", source_xid, 110, 50, "sleep", ".2",
               "mousemove", "--window", ui.window, x, y - 40, "sleep", ".2",
               "mousemove", "--window", ui.window, x, y, "sleep", ".3", "mouseup", 1)
        yield


def exercise(binary, profile):
    fixture = runpy.run_path(str(Path(__file__).with_name("remote-copy-x11.py")))
    docker = fixture["docker"]
    protocol = os.environ.get("NETCATTY_TEST_DROP_PROTOCOL", "scp")
    directory = "/home/nctclone/active shell target"
    with fixture["openssh"](log_sftp=True, sftp_subsystem=protocol != "auto-fallback") as (server, port, _, password):
        docker("exec", "-u", "nctclone", server, "sh", "-ec",
               'mkdir "$1"; touch /home/nctclone/old-sidebar.txt', "sh", directory)
        host = dict(id="drop", label="SSH drag target", protocol="ssh", hostname="127.0.0.1",
                    port=port, username="nctclone", password=password, authMethod="password",
                    sftpFileProtocol="auto" if protocol == "auto-fallback" else protocol, sftpFollowTerminalCwd=False,
                    startupCommand='cd "$HOME/active shell target" && touch /tmp/netcatty-drag-ready')
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "sftpFollowTerminalCwd": False, "terminalSettings": {"verifyHostKeys": False, "startupCommandDelayMs": 0}}}))

        folder = profile / "drag folder"
        folder.mkdir()
        (folder / "body.txt").write_text("independent directory bytes")
        single = profile / "drag file.txt"
        single.write_text("independent fallback bytes")

        def read(path):
            return docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", path)

        with native_window(binary) as ui:
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(host["label"])
            ui.wait("typed saved host name", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            ui.key("Return")
            ui.wait("SSH startup reached chosen directory", lambda: docker(
                "exec", server, "sh", "-c", "test ! -f /tmp/netcatty-drag-ready || echo ready") == "ready")
            ui.control("toggle button", "Compose Bar")
            ui.click(450, 410)
            ui.type_text("pwd > /tmp/netcatty-drag-cwd")
            ui.key("Return")
            assert ui.wait("shell confirmed working directory", lambda: read("/tmp/netcatty-drag-cwd")) == directory
            ui.click_control("button", "Open SFTP")
            ui.control(None, "old-sidebar.txt")

            for source, remote, payload in ((folder, folder.name + "/body.txt", "independent directory bytes"),
                                            (single, single.name, "independent fallback bytes")):
                with drop_paths(ui, [source], 450, 410):
                    try:
                        ui.wait(f"{source.name} arrived in the source terminal directory",
                                lambda: read(directory + "/" + remote) == payload)
                    except AssertionError:
                        print("UI", [(node.get_role_name(), node.get_name()) for node in ui.elements()
                              if node.get_role_name() in ("frame", "dialog", "page tab", "alert", "notification")], flush=True)
                        print("Remote files", docker("exec", server, "find", "/home/nctclone", "-maxdepth", "4", "-type", "f"), flush=True)
                        print("SSH activity", docker("exec", server, "cat", "/tmp/remote-copy-sshd.log"), flush=True)
                        raise
                row = ui.control(None, source.name)
                bounds = row.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                ui.control("toggle button", "Compose Bar")
                assert not read("/home/nctclone/" + remote)
                print(source.name, "arrived at the live SSH cwd and remained in the source terminal sidebar",
                      f"({bounds.width}×{bounds.height} px)", flush=True)

            proof = "terminal-responded-after-drop"
            ui.click(450, 410)
            ui.type_text(f"printf '%s' {proof} > /tmp/netcatty-drag-proof")
            ui.key("Return")
            ui.wait("original terminal accepts keyboard input", lambda: read("/tmp/netcatty-drag-proof") == proof)
            sessions = docker("exec", server, "cat", "/tmp/remote-copy-sshd.log")
            assert sum("Starting session: shell" in line for line in sessions.splitlines()) == 1
            if protocol in ("scp", "auto-fallback"):
                assert "subsystem 'sftp'" not in sessions
            else:
                assert "subsystem 'sftp'" in sessions
            print(protocol, "used the original live shell; every file was written through its sidebar", flush=True)


def roaming(binary, profile):
    from et_loopback import official_client as et_client, service as et_service

    mosh = runpy.run_path(str(Path(__file__).with_name("cold-mosh-x11.py")))
    transport = os.environ["NETCATTY_TEST_DROP_ROAMING"]
    assert transport in ("mosh", "et")
    client = mosh["official_client"]() if transport == "mosh" else et_client()
    service = mosh["mosh_service"] if transport == "mosh" else et_service
    docker = mosh["docker"]
    os.environ["PATH"] = str(client.parent) + os.pathsep + os.environ["PATH"]
    rz = Path(os.environ["NETCATTY_TEST_RZ_CLIENT"]).resolve(strict=True)
    source = profile / "roaming file.txt"
    contents = "roaming transport drop proof"
    source.write_text(contents)
    changed_source = profile / "after changing directory.txt"
    changed_source.write_text("bytes for the new terminal directory")
    with service() as (server, remote, *_):
        docker("cp", str(rz), server + ":/usr/local/bin/netcatty-test-rz")
        docker("exec", "-i", server, "sh", "-eu", input="""cat >/usr/local/bin/rz <<'SCRIPT'
#!/bin/sh
tty > "$PWD/rz-receipt"
exec /usr/local/bin/netcatty-test-rz "$@"
SCRIPT
chmod +x /usr/local/bin/rz /usr/local/bin/netcatty-test-rz
""")
        direct = {key: value for key, value in remote.items() if key not in ("moshEnabled", "etEnabled")}
        direct.update(id="direct", label="Declared transport", protocol=transport, sftpFileProtocol="sftp")
        flagged = dict(remote, id="flagged", label="Flagged transport", sftpFileProtocol="sftp")
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [direct, flagged], "keys": [], "snippets": []}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"showSftpTab": False,
            "terminalSettings": {"verifyHostKeys": False, "autocompleteEnabled": False}}}))

        def read(path):
            return docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", path)

        with native_window(binary) as ui:
            for host in (direct, flagged):
                ui.key("ctrl+j")
                search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(host["label"])
                ui.wait("filtered roaming host", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
                ui.key("Return")
                ui.control("toggle button", "Compose Bar")
                ui.wait("roaming terminal connected", lambda: any(n.get_name() == "Disconnect" and
                    n.get_state_set().contains(ui.atspi.StateType.ENABLED) for n in ui.elements()))
                work = "/home/" + remote["username"] + "/drop-" + host["id"]
                ui.click(530, 390)
                ui.type_text("mkdir -p " + shlex.quote(work) + " && cd " + shlex.quote(work)
                             + r''' && printf '\033]7;file://localhost%s\007' "$PWD" && tty > ready''')
                ui.key("Return")
                ui.wait("real roaming shell recorded its PTY", lambda: read(work + "/ready").startswith("/dev/pts/"))
                with drop_paths(ui, [source], 530, 390):
                    if host is flagged:
                        ui.wait("the flagged transport started real rz", lambda: read(work + "/rz-receipt").startswith("/dev/pts/"))
                    ui.wait("the remote directory received the external file", lambda: read(work + "/" + source.name) == contents)
                if host is direct:
                    assert not read(work + "/rz-receipt")
                print(transport, host["label"], "received the file at", work, flush=True)
                if transport == "et" and host is direct:
                    unreported = work + "/next"
                    ui.click(530, 390)
                    ui.type_text("mkdir next && cd next && tty > ready")
                    ui.key("Return")
                    ui.wait("ET changed directory without announcing it",
                            lambda: read(unreported + "/ready").startswith("/dev/pts/"))
                    with drop_paths(ui, [changed_source], 530, 390):
                        ui.wait("the destination-unknown toast appeared", lambda: any(
                            "Could not determine the current terminal folder" in (node.get_name() or "")
                            for node in ui.elements()))
                    assert not read(work + "/" + changed_source.name)
                    assert not read(unreported + "/" + changed_source.name)
                    ui.click(530, 390)
                    ui.type_text(r'''printf '\033]7;file://localhost%s\007' "$PWD" && echo ready > reported''')
                    ui.key("Return")
                    ui.wait("ET reported the new directory", lambda: read(unreported + "/reported") == "ready")
                    with drop_paths(ui, [changed_source], 530, 390):
                        ui.wait("ET dropped in its newly reported directory",
                                lambda: read(unreported + "/" + changed_source.name) == changed_source.read_text())
                    assert not read(work + "/" + changed_source.name)
                    print("ET rejected the stale directory and used the next real directory report", flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--drag-source"]:
        drag_source(sys.argv[2:])
    else:
        run_private(roaming if os.environ.get("NETCATTY_TEST_DROP_ROAMING") else exercise, __doc__)
