"""Run original Monitor against xrdp and TigerVNC in a networkless Alpine guest."""
import asyncio
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile

TEST = 'shell::plugin_settings_tests::source_monitor::compare::desktop_probes::original_monitor_desktop_probes'


async def exercise(root, guest, binary):
    counts = {'rdp': 0, 'vnc': 0}
    errors = []
    pending = set()

    async def forward(kind, reader, writer):
        pending.add(asyncio.current_task())
        child = None
        try:
            packet = b''
            if kind == 'rdp':
                packet = await asyncio.wait_for(reader.readexactly(19), 3)
                if packet != bytes.fromhex('030000130ee000000000000100080003000000'):
                    raise ValueError('unexpected negotiation')
                if (root / 'rdp-closed').exists():
                    raise AssertionError('RDP retried after revocation')
            after_revoke = (root / 'rdp-closed').exists()
            child = await asyncio.create_subprocess_exec(
                'container', 'exec', '-i', guest, 'nc', '127.0.0.1',
                '3389' if kind == 'rdp' else '5901',
                stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
            if packet:
                child.stdin.write(packet)
                await child.stdin.drain()
            banner = await asyncio.wait_for(child.stdout.readexactly(19 if packet else 12), 4)
            print(kind, banner.hex(), flush=True)
            if packet:
                assert banner[:2] == b'\x03\x00' and banner[5] == 0xd0
            else:
                assert banner.startswith(b'RFB ')
            if kind == 'vnc' and (root / 'truncate').exists():
                banner = banner[:6]
                print('Relaying partial VNC banner', flush=True)
            if kind == 'rdp' and (root / 'hold-rdp').exists():
                (root / 'rdp-waiting').touch()
                # Hold a real X.224 reply. The host must close the stream
                # before its three-second handshake timeout.
                if await asyncio.wait_for(reader.read(1), 2.5) != b'':
                    raise AssertionError('unexpected data while waiting for probe cancellation')
                (root / 'rdp-closed').touch()
                return
            writer.write(banner)
            await writer.drain()
            counts[kind] += 1
            if kind == 'vnc' and after_revoke:
                (root / 'vnc-after-revoke').touch()
        except Exception as exc:
            errors.append(exc)
            print('relay error', repr(exc), flush=True)
        finally:
            writer.close()
            if child:
                child.stdin.close()
                try:
                    await asyncio.wait_for(child.wait(), 2)
                except asyncio.TimeoutError:
                    child.kill()
                    await child.wait()
            pending.discard(asyncio.current_task())

    async def listen(kind, port=0):
        async def accept(reader, writer):
            await forward(kind, reader, writer)
        server = await asyncio.start_server(accept, '127.0.0.1', port)
        (root / kind).write_text(str(server.sockets[0].getsockname()[1]))
        return server

    rdp = await listen('rdp')
    vnc = await listen('vnc')
    proc = None
    try:
        proc = await asyncio.create_subprocess_exec(
            binary, '--ignored', '--exact', TEST, '--nocapture', '--test-threads=1',
            env=dict(os.environ, NETCATTY_DESKTOP_PROBES=str(root)))
        deadline = asyncio.get_running_loop().time() + 100
        resumed = None
        while proc.returncode is None:
            if asyncio.get_running_loop().time() > deadline:
                raise TimeoutError('GPUI desktop probe test stalled')
            if (root / 'disconnect').exists() and not (root / 'disconnect.ready').exists():
                vnc.close()
                await vnc.wait_closed()
                (root / 'disconnect.ready').touch()
            if (root / 'recover').exists() and not (root / 'recover.ready').exists():
                vnc = await listen('vnc', int((root / 'vnc').read_text()))
                resumed = counts.copy()
                (root / 'recover.ready').touch()
            if resumed and all(counts[k] >= resumed[k] + 2 for k in counts):
                (root / 'resumed').touch(exist_ok=True)
            await asyncio.sleep(.03)
        assert proc.returncode == 0 and (root / 'resumed').exists(), proc.returncode
        assert (root / 'vnc-after-revoke').exists()
        print('Completed protocol replies', counts)
    finally:
        if proc and proc.returncode is None:
            proc.kill()
            await proc.wait()
        for server in (rdp, vnc):
            server.close()
            await server.wait_closed()
        if pending:
            await asyncio.gather(*list(pending))
    assert not errors, errors


if __name__ == '__main__':
    guest, package, binary = sys.argv[1:]
    assert re.fullmatch('nc-probe-[a-z0-9-]+', guest)
    with tempfile.TemporaryDirectory(prefix='nc-probes-') as directory:
        root = Path(directory)
        shutil.copyfile(package, root / 'monitor.ncpkg')
        asyncio.run(exercise(root, guest, binary))
