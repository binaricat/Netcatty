"""A real foreground PTY process that reports its bytes and actual terminal cursor."""
import json
import os
from pathlib import Path
import select
import sys
import termios
import time
import tty

path, case = Path(sys.argv[1]), sys.argv[2]
old = termios.tcgetattr(0)
try:
    tty.setraw(0)
    setup = b"\x1b[2J\x1b[3J\x1b[H"
    if case == "first":
        data = setup+b"FIRST-TYPED\x1b7\r\nBELOWMARK\x1b8"
    elif case == "alt":
        data = setup+b"NORMAL-KEEP\x1b[?1049h\x1b[HOLD1\r\nOLD2\r\nPROMPT> typed-SUFFIX\x1b[6D\x1b7\r\nBELOWMARK\x1b8"
    else:
        data = setup+b"HISTORYBEGIN\r\n"+b"archived\r\n"*80
        data += b"\x1b[HOLD1\x1b[K\r\nOLD2\x1b[K\r\nPROMPT> typed-SUFFIX\x1b[K\x1b[6D\x1b7\r\nBELOWMARK\x1b[K\x1b8"
        if case == "margin":
            data += b"\x1b[2;5r\x1b[3;15H"
    os.write(1,data)
    # Wait for actual display acknowledgement before the window triggers Clear.
    def cursor():
        os.write(1,b"\x1b[6n")
        data=b""
        deadline=time.monotonic()+8
        while not data.endswith(b"R") and time.monotonic()<deadline:
            if select.select([0],[],[],.1)[0]: data+=os.read(0,64)
        return data.decode("ascii")
    before=cursor()
    (path/"ready").write_text(before)
    data=b""
    while b"z" not in data and select.select([0],[],[],15)[0]:
        data+=os.read(0,64)
    after=cursor()
    (path/"result.json").write_text(json.dumps([before,after,data.hex()]))
finally:
    if case=="alt": os.write(1,b"\x1b[?1049l")
    if case=="margin": os.write(1,b"\x1b[r")
    termios.tcsetattr(0,termios.TCSANOW,old)
