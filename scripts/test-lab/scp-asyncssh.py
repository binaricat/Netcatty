"""Disposable process/pipe forwarding peer for scp-reuse.sh only."""
import asyncio
import logging
import os
from pathlib import Path
import socket
import sys

import asyncssh


class Peer(asyncssh.SSHServer):
    def password_auth_supported(self):
        return True

    def validate_password(self, username, password):
        return username == 'fixture' and password == 'fixture-only'

    def auth_completed(self):
        logging.info('authenticated')

    def connection_lost(self, exc):
        logging.info('connection_lost: %r', exc, exc_info=exc)
        Path('/tmp/closed').touch()


async def pump(reader, writer):
    while data := await reader.read(65536):
        writer.write(data)
        await writer.drain()


async def feed_child(reader, stdin):
    try:
        await pump(reader, stdin)
    finally:
        stdin.close()


async def forward(process):
    if process.subsystem or not process.command:
        process.exit(1)
        return
    pipe = asyncio.subprocess.PIPE
    child = await asyncio.create_subprocess_shell(
        process.command, stdin=pipe, stdout=pipe, stderr=pipe)
    process.logger.info('child started pid=%d', child.pid)
    try:
        # The client may close the channel as soon as it receives the final ACK.
        # Own both output pumps until EOF instead of leaving redirect tasks behind.
        async with asyncio.TaskGroup() as streams:
            incoming = streams.create_task(feed_child(process.stdin, child.stdin))
            streams.create_task(pump(child.stdout, process.stdout))
            streams.create_task(pump(child.stderr, process.stderr))
            code = await child.wait()
            incoming.cancel()  # Short-lived commands don't require client EOF.
        process.logger.info('child pid=%d exited %d, outputs drained', child.pid, code)
        process.exit(code)
    except Exception:
        logging.exception('forwarding failed pid=%d', child.pid)
        raise
    finally:
        if child.returncode is None:
            child.kill()
            await child.wait()


async def main():
    if (os.environ.get('NETCATTY_SCP_LAB') != 'isolated' or os.getuid() == 0
            or not Path('/.dockerenv').exists() or socket.if_nameindex() != [(1, 'lo')]):
        raise RuntimeError('requires isolated fixture container')
    logging.basicConfig(level=logging.DEBUG, format='%(relativeCreated)9.2f %(message)s')
    logging.info('Python %s AsyncSSH %s', sys.version.split()[0], asyncssh.__version__)
    server = await asyncssh.listen(
        '127.0.0.1', 22222, server_factory=Peer, encoding=None, process_factory=forward,
        server_host_keys=[asyncssh.generate_private_key('ssh-ed25519')])
    Path('/tmp/ready').touch()
    await server.wait_closed()


if __name__ == '__main__':
    asyncio.run(main())
