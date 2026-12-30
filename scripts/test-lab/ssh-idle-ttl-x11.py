"""Exercise the Settings control, parked terminal SSH and Vault SFTP in a real GPUI window."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import time

LAB = Path(os.environ.get("NETCATTY_TEST_LAB", Path(__file__).resolve().parent))
sys.path.insert(0, str(LAB))
from native_x11 import native_window, run_private

fixture = runpy.run_path(str(LAB / "remote-copy-x11.py"))
docker, openssh = fixture["docker"], fixture["openssh"]


def configure_sftp_listener(server, reject):
    # The pooled TCP retains its original sshd configuration; only new logins see the change.
    config = "/etc/ssh/sshd_config"
    saved = "/tmp/ttl-original-sshd-config"
    if reject:
        docker("exec", server, "cp", config, saved)
        docker("exec", server, "sed", "-i", "-E",
               "s@^[[:space:]]*Subsystem[[:space:]]+sftp.*@Subsystem sftp /bin/false@", config)
        docker("exec", server, "grep", "-q", "Subsystem sftp /bin/false", config)
    else:
        docker("exec", server, "mv", saved, config)
    restart_listener = runpy.run_path(str(LAB / "ssh-idle-ttl-live.py"))["restart_listener"]
    restart_listener(server, "yes")


def set_ttl(ui, settings, current, desired, stored):
    main = ui.window

    def settings_windows():
        result = subprocess.run(
            ["xdotool", "search", "--all", "--onlyvisible", "--pid", str(ui.process.pid), "--name", "Settings"],
            capture_output=True, text=True,
        )
        return result.stdout.splitlines()

    ui.key("ctrl+comma")
    ui.window = ui.wait("Settings window for this process", lambda: next(iter(settings_windows()), None))
    ui.xdo("windowfocus", "--sync", ui.window)
    ui.control("frame", "netcatty Settings")
    ui.click(83, 84)
    search = ui.control("entry", "Search settings…")
    query = "SSH connection keep-alive"
    ui.type_text(query)
    ui.wait("settings search", lambda: ui.atspi.Text.get_text(search, 0, -1) == query)
    ui.key("Return")
    ui.control("combo box", current)
    # Searching scrolls the selected row into view. Let its physical bounds settle.
    time.sleep(.3)
    ui.click_control("combo box", current)
    ui.click_control("list item", desired)
    ui.wait("saved SSH idle TTL", lambda: json.loads(settings.read_text())["settings"]["sftpExtras"]["idleTtl"] == stored)
    ui.request_close()
    ui.wait("Settings closed", lambda: not settings_windows())
    ui.window = main
    ui.xdo("windowfocus", "--sync", main)


def exercise(binary, profile):
    with openssh() as (server, port, _, password):
        def log():
            return docker("exec", server, "cat", "/tmp/remote-copy-sshd.log")

        def sockets():
            tables = docker("exec", server, "cat", "/proc/net/tcp", "/proc/net/tcp6")
            entries = (line.split() for line in tables.splitlines())
            return {row[2] for row in entries if len(row) > 3 and row[1].endswith(":0016") and row[3] == "01"}

        def startups():
            return docker("exec", server, "sh", "-c", "cat /tmp/ttl-path 2>/dev/null || true").splitlines()

        scenario = os.environ.get("NETCATTY_TEST_IDLE_SCENARIO", "")
        if scenario == "sftp-retry":
            configure_sftp_listener(server, reject=True)
        docker("exec", "-u", "nctclone", server, "touch", "/home/nctclone/ttl-visible.txt")
        name = "TTL peer"
        host = {
            "id": "ttl-peer", "label": name, "protocol": "ssh", "hostname": "127.0.0.1", "port": port,
            "username": "nctclone", "authMethod": "password", "password": password,
            "os": "linux", "tags": [], "sftpFileProtocol": "sftp", "startupCommand": "echo RUN >> /tmp/ttl-path",
        }
        (profile / "vault.json").write_text(json.dumps({
            "schemaVersion": 1, "payload": {"hosts": [host], "keys": [], "snippets": [], "syncedAt": 0},
        }))
        settings = profile / "settings.json"
        initial = {
            "terminalSettings": {"verifyHostKeys": False, "startupCommandDelayMs": 0},
            "sftpExtras": {"idleTtl": "Never"},
            "systemPrefs": {"closeToTray": False},
        }
        if scenario == "missing":
            initial.pop("sftpExtras")
        elif scenario == "invalid":
            initial["sftpExtras"]["idleTtl"] = "legacy-invalid"
        settings.write_text(json.dumps({"settings": initial}))

        def connect(ui, index):
            ui.key("ctrl+j")
            search = ui.control("entry", "Search hosts, open tabs, ssh user@host:port, or commands...")
            ui.type_text(name)
            ui.wait("filtered host", lambda: ui.atspi.Text.get_text(search, 0, -1) == name)
            time.sleep(.18)
            ui.key("Return")
            ui.wait("remote shell startup marker", lambda: startups() == ["RUN"] * index)

        def close_terminal(ui):
            ui.open_menu(150, 22, "Close")
            ui.click_control("menu item", "Close")
            ui.wait("terminal closed", lambda: not ui.find("toggle button", "Compose Bar"))

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            connect(ui, 1)
            if scenario == "sftp-retry":
                close_terminal(ui)
                time.sleep(.7)
                assert len(sockets()) == 1 and log().count("Accepted password for nctclone") == 1
                configure_sftp_listener(server, reject=False)
                ui.open_menu(440, 220, "Open SFTP")
                ui.click_control("menu item", "Open SFTP")
                ui.control("list item", "ttl-visible.txt")
                events = log().splitlines()
                auth = [i for i, line in enumerate(events) if "Accepted password for nctclone" in line]
                sftp = [i for i, line in enumerate(events) if "subsystem 'sftp'" in line]
                assert len(auth) == 2
                assert any(auth[0] < i < auth[1] for i in sftp), "no SFTP request on the original SSH"
                assert any(i > auth[1] for i in sftp), "no SFTP request after the new authentication"
                print("The rejected warm SFTP needed exactly one fresh login to list the file", flush=True)
                return
            if scenario in ("missing", "invalid"):
                close_terminal(ui)
                started = time.monotonic()
                time.sleep(2)
                assert len(sockets()) == 1
                time.sleep(295)
                assert len(sockets()) == 1, "the fallback expired before five minutes"
                ui.wait("five-minute fallback closed the parked SSH", lambda: not sockets())
                print("Invalid or missing saved preference:", scenario, "parked SSH expired after",
                      round(time.monotonic() - started, 1), "seconds", flush=True)
                return
            first = sockets()
            assert len(first) == 1
            close_terminal(ui)
            time.sleep(1.0)
            assert sockets() == first, "closing the last terminal discarded its SSH"
            current = "Until app quit"
            for label in ("15 minutes", "30 minutes", "5 minutes", "1 minute"):
                set_ttl(ui, settings, current, label, label)
                current = label
            set_ttl(ui, settings, current, "Until app quit", "Never")
            time.sleep(60.3)
            assert sockets() == first, "the superseded one-minute timer closed the SSH"

            ui.control("frame", "Vaults")
            ui.open_menu(440, 220, "Open SFTP")
            ui.click_control("menu item", "Open SFTP")
            ui.control("list item", "ttl-visible.txt")
            assert "subsystem 'sftp'" in log()
            assert sockets() == first and log().count("Accepted password for nctclone") == 1

            ui.click(16, 22)
            ui.control("frame", "Vaults")
            connect(ui, 2)
            other = sockets() - first
            assert len(other) == 1 and log().count("Accepted password for nctclone") == 2
            close_terminal(ui)
            time.sleep(60.4)
            assert sockets() == first | other, "Never lost either the parked terminal or active SFTP"
            set_ttl(ui, settings, "Until app quit", "1 minute", "1 minute")
            ui.wait("expired terminal disconnected while SFTP remains active", lambda: sockets() == first)
            assert log().count("Accepted password for nctclone") == 2
            print("Settings retained the active SFTP and applied the new deadline to the previously parked SSH")
            ui.request_close()
            ui.process.wait(timeout=10)
            assert not sockets(), "exiting the first process left its active SFTP transport open"

        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            connect(ui, 3)
            close_terminal(ui)
            time.sleep(2)
            assert len(sockets()) == 1, "the relaunch dropped its newly parked SSH"
            started = time.monotonic() - 2
            time.sleep(55)
            assert len(sockets()) == 1, "the relaunched app expired its SSH ahead of one minute"
            ui.wait("persisted finite deadline closed the parked SSH", lambda: not sockets())
            print("The relaunched GPUI loaded 1 minute; its SSH expired after", round(time.monotonic() - started, 1), "seconds", flush=True)

            set_ttl(ui, settings, "1 minute", "Until app quit", "Never")
            connect(ui, 4)
            close_terminal(ui)
            time.sleep(1)
            assert len(sockets()) == 1 and log().count("Accepted password for nctclone") == 4
            ui.request_close()
            ui.process.wait(timeout=10)
            assert not sockets(), "normal application exit left the Never transport open"
            print("Application quit released the Never transport", flush=True)



if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] in ("--missing", "--invalid", "--sftp-retry"):
        os.environ["NETCATTY_TEST_IDLE_SCENARIO"] = sys.argv.pop(1)[2:]
    run_private(exercise, "Usage: ssh-idle-ttl-x11.py [--missing|--invalid|--sftp-retry] BINARY")
