"""Verify mixed-format paste and SSH image upload through connected terminals."""
from contextlib import closing
import json
import os
from pathlib import Path
import runpy
import shlex
import struct
import subprocess
import time

from native_x11 import native_window, run_private


def ssh(binary, profile):
    here = Path(__file__).parent
    fixture = runpy.run_path(str(here / "remote-copy-x11.py"))
    selection = runpy.run_path(str(here / "file-clipboard-formats-x11.py"))["selection"]
    docker = fixture["docker"]
    image_protocol = os.environ.get("NETCATTY_TEST_CLIPBOARD_IMAGE_PROTOCOL")
    with fixture["openssh"](log_sftp=bool(image_protocol),
                            sftp_subsystem=image_protocol != "auto-fallback") as (container, port, _, password):
        host = {"id": "clipboard", "label": "Clipboard SSH", "protocol": "ssh",
                "hostname": "127.0.0.1", "port": port, "username": "nctclone",
                "authMethod": "password", "password": password, "os": "linux", "tags": [],
                "startupCommand": "touch /tmp/clipboard-ready"}
        if image_protocol:
            cwd = "/home/nctclone/terminal copy's directory"
            docker("exec", "-u", "nctclone", container, "mkdir", cwd)
            host["startupCommand"] = f"cd {shlex.quote(cwd)} && touch /tmp/clipboard-ready"
            host["sftpFileProtocol"] = "auto" if image_protocol == "auto-fallback" else image_protocol
            host["sftpSudo"] = True
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "keys": [], "snippets": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"terminalSettings": {
            "autoUploadClipboardImageOnPaste": bool(image_protocol), "verifyHostKeys": False, "startupCommandDelayMs": 0}}}))
        source = profile / "document one.txt"
        source.write_text("local file only\n")
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts or tabs")
            ui.type_text(host["label"])
            ui.wait("filtered host", lambda: ui.atspi.Text.get_text(search, 0, -1) == host["label"])
            ui.key("Return")
            ui.wait("SSH shell is running its startup command",
                    lambda: docker("exec", container, "sh", "-c", "test ! -f /tmp/clipboard-ready || echo ready") == "ready")
            ui.click(650, 410)
            if image_protocol:
                verify_image_upload(ui, source, selection, docker, container, cwd, image_protocol)
                return
            for index, formats in enumerate(("image+text", "files+text+image")):
                marker = f"/tmp/remote-paste-{index}"
                ui.type_text("printf '%s' \"")
                with selection(source, formats):
                    ui.key("ctrl+shift+v")
                    ui.type_text('\" > ' + marker)
                    ui.key("Return")
                    ui.wait("remote shell completed the pasted command", lambda: docker(
                        "exec", container, "sh", "-c", 'test ! -f "$1" || echo done', "sh", marker) == "done")
                    actual = docker("exec", container, "cat", marker)
                    assert actual == "ordinary clipboard text", (formats, actual)
                print("SSH with image auto-upload disabled received ordinary text:", formats, flush=True)


def verify_image_upload(ui, source, selection, docker, container, cwd, protocol):
    directory = cwd + "/.netcatty-paste-images"
    previous = set()
    for index, action in enumerate(("menu", "paste")):
        marker = f"/tmp/clipboard-upload-path-{index}"
        ui.type_text("while IFS= read -r value; do if test -n \"$value\"; then "
                     f"printf '%s' \"$value\" > {marker}; break; fi; done")
        ui.key("Return")
        with selection(source, "image"):
            if action == "menu":
                ui.open_menu(650, 410, "Upload clipboard image")
                item = ui.control("menu item", "Upload clipboard image")
                bounds = item.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                print("Upload clipboard image menu row", (bounds.width, bounds.height), flush=True)
                ui.click_control("menu item", "Upload clipboard image")
            else:
                ui.key("ctrl+shift+v")

            def new_files():
                names = docker("exec", container, "sh", "-c",
                               'test ! -d "$1" || ls -1a "$1"', "sh", directory).splitlines()
                return {name for name in names if name.endswith(".png")} - previous

            new_names = ui.wait(f"{action} published an image on the SSH host", new_files)
            assert len(new_names) == 1, new_names
            previous.update(new_names)
            path = directory + "/" + new_names.pop()

            def shell_input():
                value = docker("exec", container, "sh", "-c", 'test ! -f "$1" || cat "$1"', "sh", marker)
                if not value:
                    ui.key("Return")
                    time.sleep(.2)
                return value

            assert ui.wait("source shell received the uploaded path", shell_input) == shlex.quote(path)
            contents = subprocess.check_output(["docker", "exec", container, "cat", path])
            assert contents.startswith(b"\x89PNG\r\n\x1a\n") and struct.unpack(">II", contents[16:24]) == (1, 1)
            assert docker("exec", container, "stat", "-c", "%U", path) == "nctclone"
            assert not any(name.endswith(".part") for name in docker("exec", container, "ls", "-1a", directory).splitlines())
            print(action, "published a valid PNG as nctclone and inserted its quoted path in the source shell", flush=True)

    sessions = docker("exec", container, "cat", "/tmp/remote-copy-sshd.log")
    sftp_channels = sum("subsystem 'sftp'" in line for line in sessions.splitlines())
    assert sftp_channels == (2 if protocol == "sftp" else 0), (protocol, sftp_channels)
    print(protocol, "SSH file protocol verified for both image entrances", flush=True)


def device_paste(binary, profile, protocol):
    here = Path(__file__).parent
    device_class = runpy.run_path(str(here / "protocol-login-x11.py"))["Device"]
    selection = runpy.run_path(str(here / "file-clipboard-formats-x11.py"))["selection"]
    with closing(device_class(protocol, "clipboard", {})) as device:
        device.host.pop("startupCommand")
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [device.host], "keys": [], "snippets": [], "syncedAt": 0}}))
        source = profile / "document one.txt"
        source.write_text("local file only\n")
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts or tabs")
            ui.type_text(device.label)
            ui.wait("filtered " + protocol, lambda: ui.atspi.Text.get_text(search, 0, -1) == device.label)
            ui.key("Return")
            assert device.ready.wait(6), protocol
            ui.control("toggle button", "Compose Bar")
            ui.click(650, 410)
            ui.type_text("device-ready")
            ui.wait("device received typed readiness marker", lambda: b"device-ready" in device.received)
            for index, formats in enumerate(("image+text", "files+text+image")):
                start = len(device.received)
                tail = f"-commit-{index}"
                with selection(source, formats):
                    ui.key("ctrl+shift+v")
                    ui.type_text(tail)
                    ui.wait("device received following typed marker", lambda: tail.encode() in device.received[start:])
                    actual = bytes(device.received[start:])
                    assert actual == ("ordinary clipboard text" + tail).encode(), (protocol, formats, actual)
                print(protocol, "received ordinary text for", formats, flush=True)


def exercise(binary, profile):
    protocols = ("ssh",) if os.environ.get("NETCATTY_TEST_CLIPBOARD_IMAGE_PROTOCOL") else ("ssh", "telnet", "serial")
    for protocol in protocols:
        case = profile / protocol
        case.mkdir()
        os.environ["NETCATTY_UI_TEST_PROFILE"] = str(case)
        if protocol == "ssh":
            ssh(binary, case)
        else:
            device_paste(binary, case, protocol)


if __name__ == "__main__":
    run_private(exercise, __doc__)
