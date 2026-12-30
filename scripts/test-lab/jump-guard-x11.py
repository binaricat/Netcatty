"""Open SSH through saved jump hosts from a GPUI window against two isolated servers."""
import json
import os
from pathlib import Path
import runpy
import time

from native_x11 import native_window, run_private


lab = runpy.run_path(str(Path(__file__).with_name("jump-guard-reference.py")))
docker = lab["ssh"].docker


def read(container, path):
    return docker("exec", container, "sh", "-c", 'if test -f "$1"; then cat "$1"; fi', "sh", path).strip()


def counts(container):
    data = read(container, "/tmp/remote-copy-sshd.log")
    return [data.count(prefix) for prefix in ("Connection from ", "Accepted password for nctclone")]


def bounds(ui, node):
    return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)


def press_editor_control(ui, role, name):
    def visible():
        control = bounds(ui, ui.control(role, name))
        if control.y > 75 and control.y + control.height < 715:
            return control
        ui.xdo("mousemove", "--window", ui.window, control.x + control.width // 2, 550,
               "click", "--repeat", 5, "--delay", 30, 5 if control.y > 75 else 4)

    control = ui.wait(f"visible in the editor: {name}", visible)
    ui.click(control.x + control.width // 2, control.y + control.height // 2)


def exercise(binary, profile):
    with lab["fixture"]() as (jump, target, jump_address, bastion, destination):
        hosts = []
        for protocol in ("mosh", "et", "telnet", "ssh"):
            hop_id = "hop-" + protocol
            hosts.append(dict(bastion, id=hop_id, label=hop_id, protocol=protocol,
                              hostname="localhost" if protocol == "ssh" else bastion["hostname"],
                              hostChain={"hostIds": ["unrelated-child"]}))
        for protocol in ("mosh", "et", "telnet", "ssh"):
            host = dict(destination, id="target-" + protocol, label="Guard " + protocol, autoOpenSftpPanel=False)
            if protocol == "et":
                host["group"] = "Jump Lab/Subgroup"
            else:
                host["hostChain"] = {"hostIds": ["hop-" + protocol]}
            hosts.append(host)
        hosts.extend([
            dict(destination, id="destination-mosh", label="Mosh destination", protocol="mosh",
                 hostChain={"hostIds": ["hop-et"]}),
            dict(destination, id="destination-et", label="ET destination", protocol="et",
                 hostChain={"hostIds": ["hop-mosh", "hop-et"]}),
        ])
        vault = profile / "vault.json"
        vault.write_text(json.dumps({"schemaVersion": 1, "payload": {"hosts": hosts, "keys": [], "snippets": [],
            "groupConfigs": [{"path": "Jump Lab", "hostChain": {"hostIds": ["hop-et"]}}]}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {"hotkeyScheme": "pc",
            "terminalSettings": {"verifyHostKeys": False}}}))

        def current_counts():
            return [counts(jump), counts(target)]

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")

            def edit_card(name):
                card = bounds(ui, ui.control("button", name))
                ui.open_menu(card.x + card.width // 2, card.y + card.height // 2, "Edit")
                ui.click_control("menu item", "Edit")

            if os.environ.get("NETCATTY_JUMP_PROBE") == "1":
                edit_card("Guard mosh")
                before = current_counts()
                ui.click_control("button", "Test Connection")
                for index, server in enumerate((jump, target)):
                    ui.wait("owned server reached its host-key prompt", lambda: counts(server)[0] == before[index][0] + 1)
                    ui.click_control("button", "Continue")
                ui.wait("editor probe authenticated through the owned jump host", lambda:
                        current_counts() == [[connections + 1, authentications + 1] for connections, authentications in before])
                print("Test Connection authenticated at the Mosh-declared jump and its target", flush=True)
                return

            if os.environ.get("NETCATTY_JUMP_GROUP_CHOOSER") == "1":
                edit_card("Jump Lab")
                press_editor_control(ui, "combo box", "hop-et")
                for candidate in ("hop-mosh", "hop-ssh"):
                    ui.control("list item", candidate)
                assert not ui.find("list item", "hop-et") and not ui.find("list item", "hop-telnet")
                ui.click_control("list item", "hop-mosh")
                ui.control("combo box", "hop-et, hop-mosh")
                assert json.loads(vault.read_text())["payload"]["groupConfigs"][0]["hostChain"]["hostIds"] == ["hop-et"]
                print("group chooser excluded selected ET and unsupported Telnet, appended Mosh after ET in the draft", flush=True)
                return

            def open_host(label):
                ui.key("ctrl+j")
                search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
                ui.type_text(label)
                ui.wait("Quick Switch host filter", lambda: ui.atspi.Text.get_text(search, 0, -1) == label)
                time.sleep(.2)
                ui.key("Return")

            for protocol in ("mosh", "et", "ssh"):
                before = current_counts()
                shells = read(target, "/tmp/remote-copy-sshd.log").count("Starting session: shell")
                open_host("Guard " + protocol)
                ui.wait("new authenticated target shell", lambda: current_counts()[1][1] == before[1][1] + 1)
                ui.wait("remote shell started", lambda: read(target, "/tmp/remote-copy-sshd.log").count("Starting session: shell") == shells + 1)
                ui.control("toggle button", "Compose Bar")
                proof = "/tmp/netcatty-native-guard-" + protocol
                ui.click(390, 305)
                time.sleep(.3)
                ui.key("ctrl+u")
                ui.type_text('{ tty; id -un; echo "$SSH_CONNECTION"; } > ' + proof)
                ui.key("Return")
                def proof_lines():
                    lines = read(target, proof).splitlines()
                    return lines if len(lines) == 3 else None

                tty, user, connection = ui.wait("output from the target PTY", proof_lines)
                assert tty.startswith("/dev/pts/") and user == "nctclone" and connection.split()[0] == jump_address
                assert not read(jump, proof)
                assert current_counts() == [[connections + 1, authentications + 1] for connections, authentications in before]
                print(protocol, tty, user, connection, flush=True)

            for label, error in (("Guard telnet", "(hop-telnet)"), ("Mosh destination", "Mosh does not support jump host chains"),
                                 ("ET destination", "EternalTerminal currently supports at most one jump host")):
                before = current_counts()
                open_host(label)
                ui.wait("route validation shown in the window", lambda: any(error in node.get_name() for node in ui.elements()))
                time.sleep(.8)
                assert current_counts() == before
                print(label, "rejected before either owned endpoint received TCP or authentication", flush=True)

            ui.click(20, 23)
            ui.control("frame", "Vaults")
            edit_card("Guard mosh")
            press_editor_control(ui, "button", "Configure Proxy Hosts")

            def candidate_names():
                available = ui.control(None, "Available jump hosts")
                return [child.get_name() for child in ui.children(available) if child.get_role_name() == "button"]

            def choices_ready():
                names = candidate_names()
                return names if "hop-et" in names and "hop-ssh" in names else None

            expected = ui.wait("ET and SSH offered on the jump list", choices_ready)
            assert "hop-telnet" not in expected and "hop-mosh" not in expected
            assert expected.index("hop-et") < expected.index("hop-ssh")
            first = next(child for child in ui.children(ui.control(None, "Available jump hosts"))
                         if child.get_name() == "hop-et")
            print("native ET candidate height", bounds(ui, first).height, flush=True)
            field = "bastion@jump.example.com:22"
            ui.click_control("entry", field)
            ui.type_text("hop-telnet")
            ui.click_control("button", "Add")
            ui.wait("invalid typed jump ignored", lambda: ui.atspi.Text.get_text(ui.control("entry", field), 0, -1) == "")
            assert candidate_names() == expected
            print("host chooser offered ET and SSH, excluded already selected Mosh and unsupported Telnet", flush=True)

        original = {host["id"]: host.get("hostChain") for host in hosts}
        saved = {host["id"]: host.get("hostChain") for host in json.loads(vault.read_text())["payload"]["hosts"]}
        assert saved == original


if __name__ == "__main__":
    run_private(exercise, __doc__)
