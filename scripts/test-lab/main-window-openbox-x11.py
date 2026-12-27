"""Run with a private Xvfb, Openbox or Mutter, D-Bus and empty XDG data."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace

from native_x11 import X11Window


def xdo(*args):
    return subprocess.check_output(['xdotool', *map(str, args)], text=True, timeout=15).strip()


def inspect(window):
    # Openbox reparents the client. Measure the client origin in root coordinates.
    info = subprocess.check_output(['xwininfo', '-id', window], text=True)
    bounds = tuple(map(int, re.findall(r'(?:Absolute upper-left [XY]|Width|Height):\s+(-?\d+)', info)))
    props = subprocess.check_output(['xprop', '-id', window, '_NET_WM_STATE', 'WM_NORMAL_HINTS', '_GTK_FRAME_EXTENTS'], text=True)
    print(bounds, props, flush=True)
    extents = re.search(r'_GTK_FRAME_EXTENTS\(CARDINAL\) = (.*)', props)
    if extents:
        left, right, top, bottom = map(int, extents[1].split(','))
        x, y, width, height = bounds
        bounds = x + left, y + top, width - left - right, height - top - bottom
    return bounds, all('MAXIMIZED_' + axis in props for axis in ('VERT', 'HORZ'))


def cycle(start_maximized=None, change=False):
    if start_maximized is not None:
        state.write_text(json.dumps(dict(x=157, y=113, width=1087, height=689, isMaximized=start_maximized)))
        state.chmod(0o600)
    app = subprocess.Popen([sys.argv[1]], env=env)
    try:
        window = xdo('search', '--sync', '--onlyvisible', '--pid', app.pid).splitlines()[0]
        time.sleep(3)
        initial = inspect(window)
        if change:
            x, y, _, _ = initial[0]
            xdo('mousemove', x + 550, y + 18, 'click', '--repeat', 2, '--delay', 90, 1)
            time.sleep(1)
        final = inspect(window)
        X11Window.request_close(SimpleNamespace(window=window))
        assert app.wait(timeout=15) == 0
        data = json.loads(state.read_text())
        print('exit', data, flush=True)
        return initial, final, data
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == '__main__':
    # Also run under a private, non-reparenting EWMH WM that reports state first.
    if sys.argv[2:] != ['--state-first']:
        wm = subprocess.check_output(['xprop', '-id', subprocess.check_output(
            ['xprop', '-root', '_NET_SUPPORTING_WM_CHECK'], text=True).split()[-1], '_NET_WM_NAME'], text=True)
        assert 'Openbox' in wm or 'Mutter' in wm, wm
    with tempfile.TemporaryDirectory(dir=os.environ['XDG_DATA_HOME']) as root:
        env = dict(os.environ, XDG_DATA_HOME=root)
        env.pop('NETCATTY_UI_TEST_PROFILE', None)
        state = Path(root) / 'netcatty-gpui/window-state.json'
        state.parent.mkdir()
        normal = (157, 113, 1087, 689)
        plain, first, cold, restored = cycle(False), cycle(change=True), cycle(), cycle(change=True)
        assert plain[0] == first[0] == restored[1] == (normal, False)
        assert first[1] == cold[0] == cold[1] == restored[0] and cold[0][1]
        for _, (bounds, flag), data in (plain, first, cold, restored):
            assert data['isMaximized'] == flag
            assert tuple(data[k] for k in ('x', 'y', 'width', 'height')) == normal
