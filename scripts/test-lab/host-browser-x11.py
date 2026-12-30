"""Exercise the Linux client built with --features ui-tests, WebKitGTK 4.1 and AsyncSSH."""
import asyncio
import json
import os
import secrets
import subprocess
import time

import asyncssh

from native_x11 import native_window, run_private


async def check(binary, profile):
    os.environ.update(HOME=str(profile.parent), GPUI_X11_SCALE_FACTOR="1")
    password = secrets.token_hex(16)
    key = asyncssh.generate_private_key("ssh-ed25519")
    clients, forwards, requests, direct = [], [], [], []

    async def sentinel(reader, writer):
        direct.append(writer.get_extra_info("peername"))
        writer.close()

    async def page(reader, writer):
        try:
            headers = await reader.readuntil(b"\r\n\r\n")
            path = headers.split()[1]
            requests.append(path)
            color = b"3854be" if path == b"/next" else b"138457"
            writer.write(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n"
                         b"<title>Remote</title><body style='background:#" + color + b";height:2200px'>"
                         b"<input style='width:240px;height:64px' oninput=\"fetch('/typed-'+this.value)\">"
                         b"<script>onscroll=()=>{if(scrollY>0)fetch('/scrolled')};"
                         b"onresize=()=>fetch('/resize/'+innerWidth+'/'+matchMedia('(max-width:540px)').matches)"
                         b"</script>")
            await writer.drain()
        finally:
            writer.close()

    async def terminal(process):
        if process.command:
            return process.exit(1)
        process.stdout.write("$ ")
        while True:
            try:
                if not await process.stdin.readline():
                    break
            except asyncssh.TerminalSizeChanged:
                continue

    class Server(asyncssh.SSHServer):
        def connection_made(self, conn):
            self.conn = conn

        def password_auth_supported(self):
            return True

        def validate_password(self, username, supplied):
            return username == "tester" and supplied == password

        def auth_completed(self):
            clients.append(self.conn)

        def connection_requested(self, host, port, *_):
            if host not in ("localhost", "127.0.0.1") or port != trap_port:
                return False
            forwards.append((self.conn, host))
            return self.conn.forward_connection("127.0.0.1", http.sockets[0].getsockname()[1])

    def drive():
        with native_window(binary) as ui:
            ui.control("frame", "Vaults")
            ui.wait("host list", lambda: any("Labbox" in n.get_name() for n in ui.elements()))
            ui.key("ctrl+j")
            time.sleep(.4)
            ui.type_text("Labbox")
            time.sleep(.3)
            ui.key("Return")
            ui.wait("dedicated browser SSH connection", lambda: len(clients) == 2)
            time.sleep(.5)
            ui.click(1050, 122)
            ui.type_text(f"http://localhost:{trap_port}/start")
            ui.key("Return")

            def visible(color="138457"):
                rgb = subprocess.check_output(["import", "-window", ui.window, "-crop",
                                               "420x600+860+140", "-depth", "8", "rgb:-"])
                return rgb.count(bytes.fromhex(color)) > 100_000

            # A title and HTTP response alone do not establish that GPUI painted the page.
            ui.wait("embedded WebKit pixels", visible)
            ui.click(940, 180)
            ui.type_text("linux")
            ui.wait("text delivered to the page", lambda: b"/typed-linux" in requests)
            ui.click(945, 310, 5)
            ui.wait("wheel delivered to the page", lambda: b"/scrolled" in requests)
            ui.key("ctrl+r")
            ui.wait("reload over SSH", lambda: requests.count(b"/start") == 2)
            time.sleep(.5)
            ui.click(945, 310)
            ui.key("ctrl+t")
            ui.wait("new browser tab", lambda: not visible())
            ui.click(1050, 122)
            ui.type_text(f"http://localhost:{trap_port}/second")
            ui.key("Return")
            ui.wait("second page through SSH", lambda: b"/second" in requests and visible())
            ui.click(945, 310)
            ui.key("ctrl+l")
            ui.type_text(f"http://127.0.0.1:{trap_port}/next")
            ui.key("Return")
            ui.wait("loopback IP through SSH", lambda: b"/next" in requests and visible("3854be"))
            ui.click(945, 310)
            ui.key("ctrl+w")
            ui.wait("first page restored", visible)

            # A stretched bitmap can look correct but will never change media queries.
            for start, end, narrow in [(860, 538, b"false"), (538, 902, b"true")]:
                first = len(requests)
                ui.xdo("mousemove", "--window", ui.window, start, 460, "mousedown", 1)
                for step in range(1, 11):
                    ui.xdo("mousemove", "--window", ui.window, start + (end - start) * step // 10, 460)
                    time.sleep(.06)
                ui.xdo("mouseup", 1)
                ui.wait("responsive browser viewport", lambda: any(
                    path.startswith(b"/resize/") and path.endswith(b"/" + narrow)
                    and abs(int(path.split(b"/")[2]) - (1280 - end)) <= 3
                    for path in requests[first:]))
            assert not direct, direct
            assert set(forwards) == {(clients[1], "localhost"), (clients[1], "127.0.0.1")}, forwards

    trap = await asyncio.start_server(sentinel, "127.0.0.1", 0)
    trap_port = trap.sockets[0].getsockname()[1]
    trap6 = await asyncio.start_server(sentinel, "::1", trap_port)
    http = await asyncio.start_server(page, "127.0.0.1", 0)
    async with http, trap, trap6, asyncssh.listen(
        "127.0.0.1", 0, server_factory=Server, server_host_keys=[key], server_version="OpenSSH_9.5",
        kbdint_auth=False, process_factory=terminal,
    ) as ssh:
        port = ssh.sockets[0].getsockname()[1]
        host = dict(id="lab", label="Labbox", hostname="127.0.0.1", port=port, username="tester",
                    authMethod="password", password=password, protocol="ssh", os="linux", tags=[])
        known = dict(id="trusted", hostname="127.0.0.1", port=port, keyType="ssh-ed25519",
                     publicKey=key.export_public_key().decode().strip(), fingerprint=key.get_fingerprint(),
                     discoveredAt=1)
        (profile / "vault.json").write_text(json.dumps({"schemaVersion": 1, "payload": {
            "hosts": [host], "knownHosts": [known], "snippets": [], "keys": [], "syncedAt": 0}}))
        (profile / "settings.json").write_text(json.dumps({"settings": {
            "terminalSidePanelAutoOpen": True, "terminalSidePanelAutoOpenTab": "browser"}}))
        await asyncio.to_thread(drive)
    print("PASS: WebKit pixels, typing, scroll, Ctrl+L/T/W/R, dedicated SSH and zero direct loopback connections")


if __name__ == "__main__":
    run_private(lambda binary, profile: asyncio.run(check(binary, profile)),
                "usage: host-browser-x11.py /path/to/netcatty-gpui")
