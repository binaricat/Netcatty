"""Log actual Linux directory moves in the isolated remote home, including their pairing cookie."""

import ctypes
import json
import os
from pathlib import Path
import struct

libc = ctypes.CDLL(None, use_errno=True)
fd = libc.inotify_init1(0)
if fd < 0 or libc.inotify_add_watch(fd, b"/home/nctclone", 0x40 | 0x80 | 0x200) < 0:
    raise OSError(ctypes.get_errno(), "inotify could not watch remote home")
header = struct.Struct("iIII")
with Path("/tmp/netcatty-publish-events").open("w", buffering=1) as out:
    while events := os.read(fd, 65536):
        offset = 0
        while offset < len(events):
            _, kind, cookie, length = header.unpack_from(events, offset)
            offset += header.size
            name = os.fsdecode(events[offset : offset + length].split(b"\0")[0])
            offset += length
            out.write(json.dumps([kind, cookie, name]) + "\n")
