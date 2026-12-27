"""Report test keystrokes received by a dedicated window on a remote X display."""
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


class KeyEvent(c.Structure):
    _fields_ = [
        ("type", integer), ("serial", ulong), ("send_event", integer), ("display", ptr),
        ("window", ulong), ("root", ulong), ("subwindow", ulong), ("time", ulong),
        ("x", integer), ("y", integer), ("x_root", integer), ("y_root", integer),
        ("state", uint), ("keycode", uint), ("same_screen", integer),
    ]


class XEvent(c.Union):
    _fields_ = [("key", KeyEvent), ("storage", c.c_long * 24)]


display = bind("XOpenDisplay", ptr, c.c_char_p)(os.fsencode(os.environ.get("DISPLAY", ":1")))
if not display:
    raise RuntimeError("Cannot connect to the fixture's X display")
try:
    screen = bind("XDefaultScreen", integer, ptr)(display)
    root = bind("XDefaultRootWindow", ulong, ptr)(display)
    width = bind("XDisplayWidth", integer, ptr, integer)(display, screen)
    height = bind("XDisplayHeight", integer, ptr, integer)(display, screen)
    previous, revert = ulong(), integer()
    bind("XGetInputFocus", integer, ptr, c.POINTER(ulong), c.POINTER(integer))(display, c.byref(previous), c.byref(revert))
    create = bind("XCreateSimpleWindow", ulong, ptr, ulong, integer, integer, uint, uint, uint, ulong, ulong)
    window = create(display, root, 0, 0, width, height, 0, 0, 0x193642)
    bind("XSelectInput", integer, ptr, ulong, c.c_long)(display, window, 3)  # KeyPress and KeyRelease
    bind("XMapRaised", integer, ptr, ulong)(display, window)
    bind("XSync", integer, ptr, integer)(display, 0)
    focus = bind("XSetInputFocus", integer, ptr, ulong, integer, ulong)
    focus(display, window, 1, 0)
    bind("XFlush", integer, ptr)(display)
    fd = bind("XConnectionNumber", integer, ptr)(display)
    pending = bind("XPending", integer, ptr)
    next_event = bind("XNextEvent", integer, ptr, ptr)
    keysym = bind("XLookupKeysym", ulong, ptr, integer)
    per_display = "--desktop-copy" in sys.argv
    watch = {"a", "b"} if per_display else {"j"}
    inputs = [fd] if per_display else [fd, sys.stdin]
    print("READY", flush=True)
    while True:
        ready, _, _ = select.select(inputs, [], [])
        if sys.stdin in ready:
            break
        while pending(display):
            event = XEvent()
            next_event(display, c.byref(event))
            if event.key.window == window and event.key.type == 2:
                sym = keysym(c.byref(event.key), 0)
                if sym < 128 and chr(sym) in watch:
                    print(chr(sym), os.environ["DISPLAY"] if per_display else event.key.state, flush=True)
    focus(display, previous.value, revert.value, 0)
finally:
    bind("XCloseDisplay", integer, ptr)(display)
