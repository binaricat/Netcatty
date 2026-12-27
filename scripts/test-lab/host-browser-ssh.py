"""Run with AsyncSSH and the path printed by dev-macos.py test --print-test-binary."""

import argparse
import asyncio
import os
from pathlib import Path
import secrets
import tempfile

import asyncssh


async def page(reader, writer):
    try:
        await reader.readuntil(b"\r\n\r\n")
        writer.write(b"HTTP/1.0 200 OK\r\nContent-Length: 17\r\n\r\ndedicated-browser")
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


async def check(binary, vendor):
    clients, channels = [], []
    password = secrets.token_hex(12)
    key = asyncssh.generate_private_key("ssh-ed25519")

    class Server(asyncssh.SSHServer):
        def connection_made(self, conn):
            self.conn = conn

        def password_auth_supported(self):
            return True

        def validate_password(self, username, supplied):
            return username == "testuser" and supplied == password

        def auth_completed(self):
            clients.append(self.conn)
            self.index = len(clients)

        def connection_requested(self, host, port, *_):
            if (host, port) != ("127.0.0.1", 8080):
                return False
            channels.append(self.index)
            return self.conn.forward_connection("127.0.0.1", http_port)

    async def drop_browser(marker):
        while not marker.exists():
            await asyncio.sleep(0.02)
        clients[1].abort()

    case = ("browser_auto_open_respects_live_network_banner" if vendor
            else "browser_independent_ssh_route_survives_terminal_disconnect_and_retries")
    http = await asyncio.start_server(page, "127.0.0.1", 0)
    http_port = http.sockets[0].getsockname()[1]
    async with http, await asyncssh.listen(
        "127.0.0.1", 0, server_factory=Server, server_host_keys=[key],
        server_version="Cisco-1.25" if vendor else "OpenSSH_9.5",
        kbdint_auth=False, process_factory=terminal,
    ) as ssh:
        with tempfile.TemporaryDirectory() as home:
            marker = Path(home) / "drop"
            env = dict(
                os.environ, HOME=home, TMPDIR=home, NETCATTY_UI_TEST_PROFILE=home,
                NETCATTY_BROWSER_DROP=str(marker), NETCATTY_BROWSER_PORT=str(ssh.get_port()),
                NETCATTY_BROWSER_PASSWORD=password,
                NETCATTY_BROWSER_SERVER_KEY=key.export_public_key().decode().strip(),
                NETCATTY_BROWSER_SERVER_FP=key.get_fingerprint(),
            )
            process = await asyncio.create_subprocess_exec(
                binary, case, "--ignored", "--nocapture", env=env
            )
            task = None if vendor else asyncio.create_task(drop_browser(marker))
            try:
                code = await asyncio.wait_for(process.wait(), 85)
            finally:
                if task:
                    task.cancel()
                    await asyncio.gather(task, return_exceptions=True)
                if process.returncode is None:
                    process.kill()
                    await process.wait()
            expected = (1, []) if vendor else (3, [2, 2, 3])
            observed = (len(clients), channels)
            if code or observed != expected:
                raise RuntimeError(f"{case}: exit {code}, observed {observed}, expected {expected}")
            print(f"PASS: {case}, SSH connections and HTTP channel owners {observed}")


async def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    for vendor in (False, True):
        await check(args.binary.resolve(), vendor)


if __name__ == "__main__":
    asyncio.run(main())
