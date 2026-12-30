"""Exercise stored SSH transport choices, window copies, and live protocol restore."""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

from et_loopback import official_client as et_client, service as et_service
from native_x11 import native_window, run_private


MOSH = runpy.run_path(str(Path(__file__).with_name("cold-mosh-x11.py")))
SEARCH = "Search hosts, open tabs, ssh user@host:port, or commands..."


def exercise(binary, profile):
    transport = os.environ.get("NETCATTY_TRANSPORT_SELECTION_CASE", "mosh")
    assert transport in ("mosh", "et")
    check_device = os.environ.get("NETCATTY_TRANSPORT_DEVICE_PROFILE") == "1"
    client = MOSH["official_client"]() if transport == "mosh" else et_client()
    service = MOSH["mosh_service"] if transport == "mosh" else et_service
    log_name = "/tmp/mosh-ssh.log" if transport == "mosh" else "/tmp/et-sshd"
    os.environ["PATH"] = str(client.parent) + os.pathsep + os.environ["PATH"]

    with service() as (server, remote, *other):
        docker = MOSH["docker"]
        vault = profile / "vault.json"
        restore = profile / "session-restore.json"
        other_flag = "etEnabled" if transport == "mosh" else "moshEnabled"
        remote_flag = transport + "Enabled"
        base = {k: v for k, v in remote.items() if k not in ("moshEnabled", "etEnabled", "protocol")}
        base["hostname"] = "localhost"
        hosts = [dict(base, id="follow", label="Follow Vault transport"),
                 dict(base, id="independent", label="Independent flags", protocol="ssh", **{other_flag: False}),
                 dict(base, id="explicit", label="Explicit SSH choice", protocol="ssh",
                      connectProtocolBehavior="ask", telnetEnabled=True)]

        def write_vault():
            snapshot = {"schemaVersion": 1, "payload": {"hosts": hosts, "keys": [], "snippets": []}}
            if check_device:
                now = int(time.time() * 1000)
                snapshot["completionHistory"] = [
                    dict(command="nctdevice witness-linux", hostId=key, os="linux",
                         frequency=20, createdAt=now, lastUsedAt=now)
                    for key in ("follow", "independent")
                ]
            vault.write_text(json.dumps(snapshot))

        write_vault()
        (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc", "showSftpTab": False,
            "terminalSettings": {"verifyHostKeys": False, "autocompleteEnabled": True,
                                 "autocompletePopupMenu": True},
            "systemPrefs": {"restorePreviousSession": True}}}))

        def panes():
            state = json.loads(restore.read_text())
            return [pane for workspace in state["workspaces"].values() for pane in workspace["panes"].values()]

        def counts():
            log = docker("exec", server, "cat", log_name)
            return (log.count("Connection from "), log.count("Accepted password for " + remote["username"]))

        def quick(ui, text):
            ui.key("ctrl+j")
            query = ui.control("entry", SEARCH)
            ui.type_text(text)
            ui.wait("Quick Switch selected " + text, lambda: ui.atspi.Text.get_text(query, 0, -1) == text)
            time.sleep(.2)
            ui.key("Return")

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            for index, host in enumerate(hosts, 1):
                quick(ui, host["label"])
                if host["id"] == "explicit":
                    port_entry = ui.wait("explicit SSH port in the protocol dialog", lambda: next((node for node in ui.elements()
                        if node.get_role_name() == "entry" and node.get_text_iface()
                        and ui.atspi.Text.get_text(node, 0, -1) == str(host["port"])), None))
                    bounds = port_entry.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
                    ui.click(bounds.x + 4, bounds.y + bounds.height // 2)
                    ui.key("Return")
                ui.wait("local SSH host opened its own PTY", lambda: len(ui.pty_masters()) == index)
            ui.wait("three saved sessions on disk", lambda: len(panes()) == 3)
            saved = {pane["hostId"]: pane["sshTransport"] for pane in panes()}
            assert saved == {"follow": {}, "independent": {"protocol": "ssh", other_flag: False},
                             "explicit": {"protocol": "ssh", "moshEnabled": False, "etEnabled": False}}, saved
            assert counts() == (0, 0)

            tab = ui.control("page tab", "Follow Vault transport")
            bounds = tab.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)
            ui.open_menu(bounds.x + bounds.width // 2, bounds.y + bounds.height // 2, "Copy Tab")
            ui.click_control("menu item", "Copy Tab")
            ui.wait("Copy Tab opened an independent PTY", lambda: len(ui.pty_masters()) == 4)
            ui.click(740, 390)
            ui.key("ctrl+shift+d")
            ui.wait("Split opened a second PTY beside the copy", lambda: len(ui.pty_masters()) == 5)
            ui.wait("Copy and Split retained the absent flags on disk", lambda:
                    len([p for p in panes() if p.get("hostId") == "follow" and p["sshTransport"] == {}]) == 3)
            assert counts() == (0, 0)
            print("Distinct absent, independently disabled, and explicitly disabled flags survived Copy and Split", flush=True)

        hosts[0].update(hostname="127.0.0.1", **{remote_flag: True})
        hosts[1].update(hostname="127.0.0.1", moshEnabled=True, etEnabled=True)
        hosts[2].update(moshEnabled=True, etEnabled=True)
        if check_device:
            hosts[0].update(deviceType="network", distro="ubuntu", distroMode="manual", manualDistro="cisco")
            hosts[1].update(deviceType="network", distro="cisco", distroMode="manual", manualDistro="ubuntu")
        write_vault()
        with native_window(binary) as ui:
            # ET obtains its credential through SSH and its client connects through an SSH proxy.
            expected_bootstraps = 4 if transport == "mosh" else 8
            expected = (expected_bootstraps, expected_bootstraps)
            try:
                ui.wait("all inherited sessions reached the real " + transport + " SSH bootstrap", lambda: counts() == expected)
            except AssertionError:
                print("bootstrap counts", counts(), "saved panes", [(pane.get("hostId"), pane.get("protocol"),
                      pane.get("sshTransport")) for pane in panes()], flush=True)
                print(docker("exec", server, "cat", log_name).splitlines()[-24:], flush=True)
                raise
            ui.click_control("page tab", "Explicit SSH choice")
            ui.control("toggle button", "Compose Bar")
            local = profile / "explicit-proof"
            ui.click(740, 390)
            ui.type_text('printf "%s\\n" "$$" "$(tty)" > ' + str(local))
            ui.key("Return")
            def local_proof():
                lines = local.read_text().splitlines() if local.is_file() else []
                return lines if len(lines) == 2 else None

            pid, tty = ui.wait("the explicit SSH choice has a local PTY", local_proof)
            assert Path(f"/proc/{pid}/status").is_file() and tty.startswith("/dev/pts/") and counts() == expected
            ui.click_control("page tab", "Independent flags")
            ui.control("toggle button", "Compose Bar")
            marker = "/tmp/netcatty-transport-choice-proof"
            ui.wait("selected terminal connected", lambda: any(n.get_name() == "Disconnect" and
                n.get_state_set().contains(ui.atspi.StateType.ENABLED) for n in ui.elements()))
            ui.click(740, 390)
            ui.type_text('{ id -un; tty; echo "$ET_VERSION"; } > ' + marker)
            ui.key("Return")
            proof = ui.wait("physical input reached the daemon's own remote shell", lambda: docker(
                "exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "proof", marker))
            values = proof.splitlines()
            assert values[0] == remote["username"] and values[1].startswith("/dev/pts/"), values
            if transport == "mosh":
                ui.wait("pinned Mosh client is a descendant", lambda: MOSH["running_client"](ui.process.pid, client))
            else:
                assert len(values) == 3 and values[2], values
                assert int((other[0] / "primary.count").read_text()) >= 4
            print(transport, "four restored sessions used live bootstrap and transport,",
                  "the SSH choice kept its own local PTY, remote input proof", values, flush=True)
            if check_device:
                for label, basename, expected in [
                    ("Independent flags", "detected", "witness-l plus"),
                    ("Follow Vault transport", "override", "witness-linux plus"),
                ]:
                    ui.click_control("page tab", label)
                    ui.control("toggle button", "Compose Bar")
                    ui.click(400, 390)
                    path = "/tmp/netcatty-device-" + basename
                    ui.type_text("PS1='nct@lab:~$ '; nctdevice(){ printf '%s\\n' \"$*\" > " + path
                                 + "; }; nctdevice ready")
                    ui.key("Return")

                    def received():
                        return docker("exec", server, "sh", "-c", 'test ! -f "$1" || cat "$1"', "proof", path)

                    ui.wait(label + " recording prompt", lambda: received() == "ready")
                    ui.xdo("type", "--clearmodifiers", "--delay", "58", "--", "nctdevice witness-l")
                    time.sleep(2)
                    ui.key("Down")
                    time.sleep(.5)
                    ui.type_text(" plus")
                    ui.key("Return")
                    actual = ui.wait(label + " command reached remote PTY", lambda:
                                     value if (value := received()) != "ready" else None)
                    assert actual == expected, (transport, label, actual, expected)
                    print(transport, label, "received", repr(actual), flush=True)
                saved_hosts = json.loads(vault.read_text())["payload"]["hosts"]
                assert {h["id"]: h.get("deviceType") for h in saved_hosts if h["id"] != "explicit"} == {
                    "follow": "network", "independent": "network"
                }


def reference(checkout):
    transport = os.environ.get("NETCATTY_TRANSPORT_SELECTION_CASE", "mosh")
    assert transport in ("mosh", "et")
    devices = ("override", "detected") if os.environ.get("NETCATTY_TRANSPORT_DEVICE_PROFILE") == "1" else (None,)
    for device in devices:
        run_reference(checkout, transport, device)


def run_reference(checkout, transport, device):
    client = MOSH["official_client"]() if transport == "mosh" else et_client()
    lab = MOSH["mosh_service"] if transport == "mosh" else et_service
    with ExitStack() as cleanup:
        server, remote, *other = cleanup.enter_context(lab())
        installed = Path(checkout) / "resources" / transport / "linux-x64" / client.name
        if installed.exists():
            assert installed.read_bytes() == client.read_bytes()
        else:
            installed.parent.mkdir(parents=True, exist_ok=True)
            installed.symlink_to(client)
            cleanup.callback(installed.unlink)
        remote_kind = "moshEnabled" if transport == "mosh" else "etEnabled"
        opposite_kind = "etEnabled" if transport == "mosh" else "moshEnabled"
        original = {k: v for k, v in remote.items() if k != remote_kind}
        original.update(id="inherited", label="Inherited transport")
        if transport == "et":
            original[opposite_kind] = False
        local = dict(original, id="explicit", label="Explicit SSH", hostname="localhost",
                     moshEnabled=False, etEnabled=False)
        fixture = {"initial": [original, local], "current": [dict(host, moshEnabled=True, etEnabled=True) for host in (original, local)]}
        if device:
            detected, manual = ("cisco", "ubuntu") if device == "detected" else ("ubuntu", "cisco")
            fixture["current"][0].update(deviceType="network", distro=detected, distroMode="manual", manualDistro=manual)
            fixture["checkDevice"] = True
        env = {**os.environ, "NETCATTY_SSH_SELECTION_LAB": transport,
               "NETCATTY_CWD_FIXTURE": json.dumps(fixture), "NETCATTY_" + transport.upper() + "_LAB": server,
               "NETCATTY_TRANSPORT_DEVICE_REFERENCE": device or ""}
        if other:
            env["NETCATTY_ET_DIR"] = str(other[0])
        runner = Path(__file__).with_name("restore-cwd-reference.cjs")
        subprocess.run(["xvfb-run", "-a", "node", runner, checkout], env=env, check=True)


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--reference":
        reference(sys.argv[2])
    else:
        run_private(exercise, __doc__)
