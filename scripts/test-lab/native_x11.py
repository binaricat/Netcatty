"""Run Linux GPUI tests in their own X server, D-Bus session and profile."""
from contextlib import contextmanager
import ctypes
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time


class X11Window:
    def __init__(self, process, atspi, glib):
        self.process = process
        self.atspi = atspi
        self.glib = glib
        self.window = self.wait("GPUI X11 window", self.find_window)
        self.xdo("windowfocus", "--sync", self.window)
        # Coordinate-based interaction tests use a fixed viewport, independent of startup defaults.
        geometry = self.xdo("getwindowgeometry", "--shell", self.window).splitlines()
        if "WIDTH=1280" not in geometry or "HEIGHT=800" not in geometry:
            self.xdo("windowsize", "--sync", self.window, 1280, 800)
            geometry = self.xdo("getwindowgeometry", "--shell", self.window).splitlines()
        assert "WIDTH=1280" in geometry and "HEIGHT=800" in geometry, geometry

    def wait(self, description, read):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(f"GPUI exited ({self.process.returncode}) while waiting for {description}")
            context = self.glib.MainContext.default()
            while context.pending():
                context.iteration(False)
            try:
                value = read()
                if value:
                    return value
            except self.glib.Error:
                # AccessKit may replace a node between enumeration and reading it.
                pass
            time.sleep(.08)
        raise AssertionError(f"Timed out waiting for {description}")

    def xdo(self, *args):
        return subprocess.check_output(["xdotool", *map(str, args)], text=True).strip()

    def find_window(self):
        result = subprocess.run(["xdotool", "search", "--all", "--onlyvisible", "--pid",
                                 str(self.process.pid), "--name", ".*"], capture_output=True, text=True)
        ids = result.stdout.split()
        if len(ids) == 1 and self.xdo("getwindowpid", ids[0]) == str(self.process.pid):
            return ids[0]

    def children(self, node):
        node.clear_cache()
        return [node.get_child_at_index(i) for i in range(node.get_child_count())]

    def elements(self):
        nodes = [app for app in self.children(self.atspi.get_desktop(0))
                 if app and app.get_process_id() == self.process.pid]
        while nodes:
            node = nodes.pop()
            yield node
            nodes.extend(child for child in self.children(node) if child)

    def find(self, role, name):
        roles = ("button", "push button") if role == "button" else (role,)
        return next((n for n in self.elements() if n.get_name() == name and (role is None or n.get_role_name() in roles)), None)

    def control(self, role, name):
        return self.wait(f"{role} {name}", lambda: self.find(role, name))

    def click(self, x, y, button=1):
        assert self.xdo("getwindowpid", self.window) == str(self.process.pid)
        self.xdo("mousemove", "--window", self.window, int(x), int(y), "click", button)

    def open_menu(self, x, y, expected):
        # On Linux the tab strip follows the newly active tab after its first frame.
        def shown():
            if self.find("menu item", expected):
                return True
            self.click(x, y, 3)
            time.sleep(.3)
            return self.find("menu item", expected)
        self.wait(f"context menu containing {expected}", shown)

    def activate_menu_item_with_keyboard(self, expected):
        def focused_label():
            return next((node.get_name() for node in self.elements()
                         if node.get_role_name() == "menu item"
                         and node.get_state_set().contains(self.atspi.StateType.FOCUSED)), None)

        self.key("Home")
        label = self.wait("first context menu item focused", focused_label)
        while label != expected:
            self.key("Down")
            label = self.wait(f"context menu focus advanced toward {expected}", lambda: next_label
                              if (next_label := focused_label()) not in (None, label) else None)
        self.key("Return")

    def click_control(self, role, name):
        rect = self.control(role, name).get_component_iface().get_extents(self.atspi.CoordType.WINDOW)
        assert rect.width > 0 and rect.height > 0, (role, name, rect)
        self.click(rect.x + rect.width / 2, rect.y + rect.height / 2)

    def key(self, chord):
        assert self.xdo("getwindowfocus") == self.window
        self.xdo("key", "--clearmodifiers", chord)

    def type_text(self, value):
        assert self.xdo("getwindowfocus") == self.window
        self.xdo("type", "--clearmodifiers", "--delay", 12, "--", value)

    def request_close(self):
        # Xvfb has no window manager. Send the same WM_DELETE_WINDOW message as a titlebar close.
        names = subprocess.check_output(["xlsatoms", "-name", "WM_PROTOCOLS", "-name", "WM_DELETE_WINDOW"], text=True)
        protocols, delete = [int(line.split()[0]) for line in names.splitlines()]
        window = int(self.window)
        event = struct.pack("=BBHII5I", 33, 32, 0, window, protocols, delete, 0, 0, 0, 0)
        xcb = ctypes.CDLL("libxcb.so.1")
        xcb.xcb_connect.restype = ctypes.c_void_p
        connection = ctypes.c_void_p(xcb.xcb_connect(None, None))
        try:
            cookie = xcb.xcb_send_event_checked(connection, 0, window, 0, event)
            xcb.xcb_request_check.restype = ctypes.c_void_p
            assert not xcb.xcb_request_check(connection, cookie)
        finally:
            xcb.xcb_disconnect(connection)

    def pty_masters(self):
        # Duplicated master descriptors refer to the same Linux PTY index.
        result = set()
        for descriptor in Path(f"/proc/{self.process.pid}/fdinfo").iterdir():
            try:
                for line in descriptor.read_text().splitlines():
                    if line.startswith("tty-index:"):
                        result.add(int(line.split()[1]))
            except FileNotFoundError:
                continue
        return result


@contextmanager
def native_window(binary):
    import gi
    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    subprocess.run(["busctl", "--user", "set-property", "org.a11y.Bus", "/org/a11y/bus",
                    "org.a11y.Status", "IsEnabled", "b", "true"], check=True)
    process = subprocess.Popen([binary])
    try:
        yield X11Window(process, Atspi, GLib)
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def run_private(exercise, usage, *, accessibility=True):
    if len(sys.argv) == 4 and sys.argv[1] == "--private-session":
        exercise(Path(sys.argv[2]), Path(sys.argv[3]))
        return
    if len(sys.argv) != 2:
        sys.exit(usage)
    binary = Path(sys.argv[1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="netcatty-x11-") as tmp:
        root = Path(tmp)
        env = dict(os.environ)
        for key in ("AT_SPI_BUS_ADDRESS", "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY"):
            env.pop(key, None)
        for key, leaf in (("NETCATTY_UI_TEST_PROFILE", "profile"), ("XDG_RUNTIME_DIR", "runtime"),
                          ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "config"), ("XDG_CACHE_HOME", "cache")):
            (root / leaf).mkdir(mode=0o700)
            env[key] = str(root / leaf)
        runner = ["xvfb-run", "-a", "-n", "93", "-s", "-screen 0 1440x1000x24 -nolisten tcp"]
        if accessibility:
            runner.extend(("dbus-run-session", "--"))
        else:
            env["NO_AT_BRIDGE"] = "1"
        runner.extend((sys.executable, str(Path(sys.argv[0]).resolve()), "--private-session",
                       str(binary), env["NETCATTY_UI_TEST_PROFILE"]))
        subprocess.run(runner, env=env, check=True)
