"""Report pointer and key input received by a fullscreen window on a remote X display.

Used by scripts/test-lab/catty-tools-e2e.py to prove that remote_desktop_act really
injected input into the VNC target. Prints READY once the window is mapped and focused,
then one line per event: "key <keysym> <state>", "button <n> <x> <y>", "motion <x> <y>".
"""
import ctypes as c
import os
import select
import sys

x11 = c.CDLL("libX11.so.6")
ptr, ulong, uint, integer = c.c_void_p, c.c_ulong, c.c_uint, c.c_int


def bind(name, result, *args):
    function = getattr(x11, name)
    function.restype = result
    function.argtypes = args
    return function


class Event(c.Structure):  # a Union would put every field at offset 0
    _fields_ = [
        ("type", integer), ("serial", ulong), ("send_event", integer), ("display", ptr),
        ("window", ulong), ("root", ulong), ("subwindow", ulong), ("time", ulong),
        ("x", integer), ("y", integer), ("x_root", integer), ("y_root", integer),
        ("state", uint), ("keycode", uint), ("same_screen", integer),
        ("button", uint), ("pad", c.c_long * 12),
    ]


display = bind("XOpenDisplay", ptr, c.c_char_p)(os.fsencode(os.environ.get("DISPLAY", ":1")))
if not display:
    raise RuntimeError("Cannot connect to the remote display")
screen = bind("XDefaultScreen", integer, ptr)(display)
root = bind("XDefaultRootWindow", ulong, ptr)(display)
width = bind("XDisplayWidth", integer, ptr, integer)(display, screen)
height = bind("XDisplayHeight", integer, ptr, integer)(display, screen)
create = bind("XCreateSimpleWindow", ulong, ptr, ulong, integer, integer, uint, uint, uint, ulong, ulong)
window = create(display, root, 0, 0, width, height, 0, 0, 0x193642)
# KeyPress | ButtonPress | ButtonRelease | PointerMotion
bind("XSelectInput", integer, ptr, ulong, c.c_long)(display, window, 0x1 | 0x4 | 0x8 | 0x40)
bind("XMapRaised", integer, ptr, ulong)(display, window)
bind("XSync", integer, ptr, integer)(display, 0)
bind("XSetInputFocus", integer, ptr, ulong, integer, ulong)(display, window, 1, 0)
bind("XFlush", integer, ptr)(display)
fd = bind("XConnectionNumber", integer, ptr)(display)
next_event = bind("XNextEvent", integer, ptr, ptr)
lookup = bind("XLookupKeysym", ulong, ptr, integer)
to_string = bind("XKeysymToString", c.c_char_p, ulong)
print("READY", flush=True)
event = Event()
while True:
    ready, _, _ = select.select([fd], [], [])
    if not ready:
        continue
    next_event(display, c.byref(event))
    if event.type == 2:  # KeyPress
        name = to_string(lookup(c.byref(event), 0)) or b"?"
        print(f"key {name.decode()} {event.state}", flush=True)
    elif event.type == 4:  # ButtonPress; the button number sits where KeyEvent has keycode
        print(f"button {event.keycode} {event.x_root} {event.y_root} state={event.state}", flush=True)
    elif event.type == 5:  # ButtonRelease
        print(f"release {event.keycode} {event.x_root} {event.y_root}", flush=True)
    elif event.type == 6:  # MotionNotify
        print(f"motion {event.x_root} {event.y_root}", flush=True)
