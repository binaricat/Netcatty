"""Loopback peer for the remote split appearance test. Never execute SSH input."""
import asyncio
import itertools
import os
from pathlib import Path
import shlex
import sys
from tempfile import TemporaryDirectory

import asyncssh


async def terminal(proc):
    dirs = proc.channel.get_connection().login_dirs
    cmd = proc.command
    if cmd is not None:
        if cmd.startswith("exec sh -c '# Return the terminal login shells"):
            for pid in dirs:
                proc.stdout.write(pid + '\n')
        elif cmd.startswith('NETCATTY_LOGIN_PID='):
            pid = cmd.partition('=')[2].partition(' ')[0]
            if pid not in dirs:
                proc.exit(1)
                return
            proc.stdout.write(dirs[pid] + '\n')
        elif cmd == 'printf still-connected':
            proc.stdout.write('still-connected')
        else:
            proc.exit(1)
            return
        proc.exit(0)
        return

    pid = str(next(proc.channel.get_connection().pids))
    dirs[pid] = '/home/testuser'
    try:
        proc.stdout.write('testuser@fixture:~$ ')
        while True:
            try:
                line = await proc.stdin.readline()
            except asyncssh.TerminalSizeChanged as resize:
                print('resize', resize.width, resize.height, flush=True)
                continue
            if not line:
                break
            args = shlex.split(line.partition('&&')[0])
            if args[:1] == ['cd'] and args[-1] in ('/', '/tmp'):
                dirs[pid] = args[-1]
                proc.stdout.write(f'\033]7;file://localhost{dirs[pid]}\007')
            proc.stdout.write('testuser@fixture:~$ ')
    except asyncssh.ConnectionLost:
        pass
    finally:
        del dirs[pid]


async def main(command):
    client = asyncssh.generate_private_key('ssh-ed25519')
    public = client.convert_to_public()

    class Peer(asyncssh.SSHServer):
        def connection_made(self, conn):
            conn.login_dirs = {}
            conn.pids = itertools.count(100)

        def public_key_auth_supported(self):
            return True

        def validate_public_key(self, username, key):
            return username == 'testuser' and key == public

    lab = Path(__file__).resolve().parents[2] / 'evidence/test-lab'
    lab.mkdir(mode=0o700, parents=True, exist_ok=False)
    key = lab / 'id_ed25519'
    try:
        with TemporaryDirectory() as tmp:
            async with asyncssh.listen(
                '127.0.0.1', 22222, config=None, server_factory=Peer,
                server_host_keys=[asyncssh.generate_private_key('ssh-ed25519')],
                process_factory=terminal,
            ):
                with key.open('xb') as out:
                    os.fchmod(out.fileno(), 0o600)
                    out.write(client.export_private_key())
                child = await asyncio.create_subprocess_exec(
                    *command, cwd=tmp, env=dict(os.environ, HOME=tmp, TMPDIR=tmp,
                        CFFIXED_USER_HOME=tmp, NETCATTY_UI_TEST_PROFILE=tmp + '/profile',
                        XDG_CONFIG_HOME=tmp + '/config', XDG_CACHE_HOME=tmp + '/cache'))
                try:
                    return await child.wait()
                finally:
                    if child.returncode is None:
                        child.kill()
                        await child.wait()
    finally:
        key.unlink(missing_ok=True)
        lab.rmdir()


if __name__ == '__main__':
    if len(sys.argv) < 2:
        sys.exit('usage: appearance-pty.py /absolute/path/to/test [args ...]')
    sys.exit(asyncio.run(main(sys.argv[1:])))
