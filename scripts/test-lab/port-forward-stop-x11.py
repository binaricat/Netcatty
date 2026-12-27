"""Run with GPUI_BINARY or --reference ELECTRON_CHECKOUT VITE_DIST. NETCATTY_STOP_CASE=release|timeout|single|peer|peer-close|peer-same|peer-primary-close."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import runpy
import select
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time

from native_x11 import native_window, run_private


LAB = Path(__file__).resolve().parent
ssh_fixture = runpy.run_path(str(LAB / "port-forward-hostkey-x11.py"))
banner = ssh_fixture["banner"]


class ThreadingServer(socketserver.ThreadingTCPServer):
    daemon_threads = True


@contextmanager
def listen(handler):
    with ThreadingServer(("127.0.0.1", 0), handler) as listener:
        worker = threading.Thread(target=listener.serve_forever, kwargs={"poll_interval": .05}, daemon=True)
        worker.start()
        try:
            yield listener.server_address[1]
        finally:
            listener.shutdown()
            worker.join()


def reply_gate(port, gate):
    class Relay(socketserver.BaseRequestHandler):
        def handle(self):
            with socket.create_connection(("127.0.0.1", port)) as server:
                peers = {self.request: server, server: self.request}
                queued = bytearray()
                try:
                    while True:
                        if queued and not gate.exists():
                            self.request.sendall(queued)
                            queued.clear()
                        for source in select.select(list(peers), [], [], .015)[0]:
                            data = source.recv(65536)
                            if not data:
                                return
                            if source is server and gate.exists():
                                queued.extend(data)
                                gate.with_name("reply-held").touch()
                            else:
                                peers[source].sendall(data)
                except OSError:
                    return
    return Relay


class Marker(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(b"reverse-A\r\n")


def reverse_marker(container, port):
    command = f'exec 3<>/dev/tcp/127.0.0.1/{port} && read -r -u 3 line && echo "$line"'
    result = subprocess.run(["docker", "exec", container, "bash", "-c", command],
                            capture_output=True, text=True, timeout=2)
    return result.stdout.strip()


def listening(container, port):
    table = ssh_fixture["docker"]("exec", container, "cat", "/proc/net/tcp")
    return any(row.split()[1].endswith(f":{port:04X}") and row.split()[3] == "0A"
               for row in table.splitlines()[1:])


@contextmanager
def setup(folder):
    with ssh_fixture["fixture"]("auto") as spec:
        gate = folder / "hold-reply"
        server_port = spec["servers"][0]["port"]
        with listen(reply_gate(server_port, gate)) as relay, listen(Marker) as destination:
            spec["hosts"][0]["port"] = relay
            spec["rules"][0].update(type="remote", localPort=29124, remotePort=destination)
            spec.update(gate=str(gate), remoteListen=29124)
            try:
                yield spec
            finally:
                gate.unlink(missing_ok=True)


def verify_peer_stop(ui, gate, remote, server, local):
    session = runpy.run_path(str(LAB / "local-reconnect-x11.py"))
    if mode != "peer-same":
        ui.click_control("button", "Add and continue")
        ui.wait("A reverse tunnel", lambda: listening(server, remote) and reverse_marker(server, remote) == "reverse-A")
    session["open_saved"](ui)
    session["tab_action"](ui, "Copy Tab to New Window")
    main = session["focus_popup"](ui)
    peer = ui.window
    ui.xdo("windowsize", "--sync", peer, 1280, 800)

    def activate(xid):
        ui.window = xid
        ui.xdo("windowraise", xid, "windowfocus", "--sync", xid)

    def show_rules(xid):
        activate(xid)
        def open_vault():
            ui.click(16, 22)
            return ui.xdo("getwindowname", xid) == "Vaults"
        ui.wait("Vault in the intended X11 window", open_vault)
        ui.click(104, 264)
        def rules_visible():
            for node in ui.elements():
                if node.get_role_name() != "button" or node.get_name() != "Stop all":
                    continue
                frame = node
                while frame and frame.get_role_name() != "frame":
                    frame = frame.get_parent()
                if frame and frame.get_state_set().contains(ui.atspi.StateType.ACTIVE):
                    return True
            return False
        ui.wait("rules in the active Vault", rules_visible)

    def toggle_b():
        # Second rule's icon in the three-column grid on the fixed-size display.
        ui.click(884, 182)

    def b_live():
        return "tunnel-B" in banner(local)

    show_rules(main)
    show_rules(peer)
    if mode == "peer-same":
        def dials():
            return ssh_fixture["docker"]("exec", server, "cat", "/tmp/sshd.log").count("Connection from")
        before = dials()
        gate.touch()
        activate(main)
        ui.click(466, 73)
        ui.wait("main SSH connection reaches the server", lambda: dials() > before)
        activate(peer)
        ui.click(466, 73)
        time.sleep(.5)
        count = dials() - before
        gate.unlink()
        print("Server-side SSH connections following the two Start all clicks:", count, flush=True)
        assert count == 1, "Duplicate SSH startup in separate windows"
        activate(main)
        ui.control("dialog", "Confirm this host key")
        activate(peer)
        ui.click(579, 73)

        def challenges():
            return [n for n in ui.elements() if n.get_role_name() == "dialog" and n.get_name() == "Confirm this host key"]

        def peer_can_restart():
            for node in ui.elements():
                if node.get_role_name() != "button" or node.get_name() != "Start all":
                    continue
                frame = node
                while frame and frame.get_role_name() != "frame":
                    frame = frame.get_parent()
                if frame and frame.get_state_set().contains(ui.atspi.StateType.ACTIVE):
                    return node.get_state_set().contains(ui.atspi.StateType.ENABLED)
            return False

        ui.wait("secondary can restart after cancelling the first handshake", peer_can_restart)
        assert len(challenges()) == 1
        ui.click(466, 73)
        ui.wait("secondary starts one fresh SSH connection", lambda: dials() == before + 2)
        ui.wait("each window has its own host-key challenge", lambda: len(challenges()) == 2)
        activate(main)
        ui.click_control("button", "Continue")
        ui.wait("answering the cancelled challenge leaves the secondary prompt pending", lambda: len(challenges()) == 1)
        assert not listening(server, remote)
        activate(peer)
        ui.click_control("button", "Add and continue")
        ui.wait("the peer's retry serves the real stream", lambda: listening(server, remote) and reverse_marker(server, remote) == "reverse-A")
        activate(main)
        ui.click(579, 73)
        ui.wait("primary stops the secondary's retry", lambda: not listening(server, remote))
        print("The cancelled primary challenge could not approve the secondary retry.")
        return
    toggle_b()
    ui.click_control("button", "Add and continue")
    ui.wait("B through the second window", b_live)
    if mode == "peer-primary-close":
        activate(main)
        ui.request_close()
        ui.wait("only the secondary application window remains", lambda: ui.find_window() == peer)
        assert reverse_marker(server, remote) == "reverse-A" and b_live()
        activate(peer)
        ui.request_close()
        ui.process.wait(timeout=20)
        assert ui.process.returncode == 0
        assert not listening(server, remote) and not b_live()
        print("Both routes kept working with only the secondary window open. Exiting released both listeners.")
        return
    if mode == "peer-close":
        ui.request_close()
        ui.wait("the secondary window closes, leaving only the primary", lambda: ui.find_window() == main)
        activate(main)
        assert reverse_marker(server, remote) == "reverse-A"
        for _ in range(4):
            time.sleep(.5)
            assert b_live(), "Closing the initiating window stopped the saved B forwarding rule"
        return
    toggle_b()
    ui.wait("B is stopped before the main window starts the batch", lambda: not b_live())
    show_rules(main)
    gate.touch()
    start = time.monotonic()
    ui.click_control("button", "Stop all")
    ui.wait("A listener closed while acknowledgement held", lambda: not listening(server, remote))
    activate(peer)
    toggle_b()
    ui.wait("B is now running in the peer", b_live)
    elapsed = time.monotonic() - start
    assert elapsed < 4.5, "B must start before A can time out"
    print("B served its own SSH banner while A's cancellation had been pending for", round(elapsed, 3), "seconds.", flush=True)
    gate.unlink()
    def local_listener():
        rows = Path("/proc/net/tcp").read_text().splitlines()[1:]
        return any(row.split()[1].endswith(f":{local:04X}") and row.split()[3] == "0A" for row in rows)
    ui.wait("B listener closed by the main batch", lambda: not local_listener())
    assert not b_live()
    print("Main Stop all also closed the listener started by the secondary window.", flush=True)


def native(binary, profile):
    with setup(profile) as spec:
        hosts, rules, servers = (spec[key] for key in ("hosts", "rules", "servers"))
        gate, remote, cid = Path(spec["gate"]), spec["remoteListen"], servers[0]["id"]
        local = rules[1]["localPort"]
        if mode.startswith("peer"):
            if mode == "peer-same":
                rules[:] = rules[:1]
                rules[0]["autoStart"] = False
            else:
                rules[1]["autoStart"] = False
            hosts.append(dict(id="local", label="Snapshot host", hostname="localhost", username="", tags=[],
                              os="linux", protocol="local", localShell="/bin/bash", localShellArgs=["--noprofile", "--norc"]))
        (profile / "vault.json").write_text(json.dumps(dict(schemaVersion=1, payload=dict(
            hosts=hosts, portForwardingRules=rules, keys=[], snippets=[], syncedAt=0))))
        settings = {"terminalSettings": {"verifyHostKeys": True}}
        if mode == "peer-primary-close":
            settings["systemPrefs"] = {"closeToTray": False}
        (profile / "settings.json").write_text(json.dumps({"settings": settings}))

        def both_ready():
            return listening(cid, remote) and reverse_marker(cid, remote) == "reverse-A" and "tunnel-B" in banner(local)

        with native_window(binary) as ui:
            if mode.startswith("peer"):
                verify_peer_stop(ui, gate, remote, cid, local)
                return
            for _ in servers:
                ui.control("dialog", "Confirm this host key")
                ui.click_control("button", "Add and continue")
                time.sleep(.2)
            ui.wait("both original SSH routes delivered their own marker", both_ready)
            ui.click_control("button", "Port Forwarding")
            if mode == "single":
                # The first card's unlabelled icon button in the 1280x800 private window.
                ui.click(533, 182)
                ui.wait("single Stop released rule A", lambda: not listening(cid, remote))
                assert "tunnel-B" in banner(local)
                def start_available():
                    node = ui.find("button", "Start all")
                    return node and node.get_state_set().contains(ui.atspi.StateType.ENABLED)

                ui.wait("rule A is startable", start_available)
                gate.touch()
                ui.click(533, 182)
                ui.wait("first SSH reply held while starting", gate.with_name("reply-held").exists)
                ui.click(533, 182)
                gate.unlink()
                ui.wait("rule A is startable again after cancelling its pending start", start_available)
                assert not listening(cid, remote)
                assert "tunnel-B" in banner(local)
                ui.click(533, 182)
                ui.wait("single Start reacquired A's original port and B still delivers", both_ready)
                print("Stopped A, cancelled its pending SSH start, then restarted A. Both original routes delivered.")
                return
            gate.touch()
            ui.click_control("button", "Stop all")
            ui.wait("first OpenSSH server removed its remote listener", lambda: not listening(cid, remote))
            time.sleep(.15)
            second = banner(local)
            print("Before A's SSH cancellation acknowledgement, B delivered", repr(second), flush=True)
            assert "tunnel-B" in second, "Stop all stopped B before A's cancellation completed"
            if mode == "timeout":
                ui.wait("B stops after A times out while replies remain withheld", lambda: not banner(local))
            gate.unlink()
            ui.wait("both listeners released", lambda: not listening(cid, remote) and not banner(local))
            ui.click_control("button", "Start all")
            ui.wait("both rules reacquired their own original ports", both_ready)
            print("Restarted both routes on their original ports and verified both markers.", flush=True)


if __name__ == "__main__":
    mode = os.environ.get("NETCATTY_STOP_CASE", "release")
    if mode not in ("release", "timeout", "single", "peer", "peer-close", "peer-same", "peer-primary-close"):
        raise ValueError(f"Unknown NETCATTY_STOP_CASE: {mode}")
    if sys.argv[1:2] == ["--reference"]:
        with tempfile.TemporaryDirectory() as tmp:
            with setup(Path(tmp)) as spec:
                config = Path(tmp) / "spec.json"
                config.touch(mode=0o600)
                config.write_text(json.dumps(spec))
                subprocess.run(["xvfb-run", "-a", "-n", "212", "-s", "-screen 0 1440x1000x24 -nolisten tcp",
                                "node", LAB / "session-window-reference.cjs", *sys.argv[2:]],
                               env={**os.environ, "NETCATTY_STOP_SPEC": str(config)}, check=True)
    else:
        run_private(native, __doc__)
