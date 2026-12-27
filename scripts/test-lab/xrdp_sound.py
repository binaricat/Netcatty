"""Send stereo PCM to the isolated xrdp fixture's display-10 sound endpoint."""
import glob
import math
import os
import socket
import struct
import time

deadline = time.monotonic() + 10
while time.monotonic() < deadline:
    paths = (glob.glob(f"/var/run/xrdp/{os.getuid()}/*audio_out_socket_10")
             + glob.glob("/run/xrdp/sockdir/*audio_out_socket_10")
             + glob.glob("/tmp/.xrdp/*audio_out_socket_10"))
    if paths:
        break
    time.sleep(0.05)
else:
    raise RuntimeError("xrdp did not negotiate an audio output")

with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sound:
    sound.connect(paths[0])
    for block in range(24):
        chunk = bytearray()
        for frame in range(block * 2048, (block + 1) * 2048):
            sample = round(12000 * math.sin(2 * math.pi * 440 * frame / 44100))
            chunk.extend(struct.pack("<hh", sample, sample))
        # xrdp chansrv sound input uses message type 0 followed by the total length.
        sound.sendall(struct.pack("<II", 0, len(chunk) + 8) + chunk)
        time.sleep(0.04)
