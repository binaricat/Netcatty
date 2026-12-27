"""Run in a private 1920x1080 Xvfb, with a fresh HOME and XDG directories."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace

from native_x11 import X11Window


def xdo(*args):
    return subprocess.check_output(['xdotool', *map(str, args)], text=True, timeout=20).strip()


def geometry(window):
    fields = dict(line.split('=') for line in xdo('getwindowgeometry', '--shell', window).splitlines())
    return tuple(int(fields[k]) for k in ('X', 'Y', 'WIDTH', 'HEIGHT'))


def check_saved(expected):
    data = json.loads(state.read_text())
    print('saved', data)
    assert tuple(data[k] for k in ('x', 'y', 'width', 'height')) == expected
    assert data['isMaximized'] is False
    assert state.stat().st_mode & 0o777 == 0o600


def launch(expected, change=None, wait=False):
    app = subprocess.Popen([sys.argv[1]], env=env)
    try:
        window = xdo('search', '--sync', '--all', '--onlyvisible', '--pid', app.pid, '--name', '.*')
        time.sleep(2)
        actual = geometry(window)
        print('opened', actual)
        assert actual == expected
        if change:
            if change[2:] != actual[2:]:
                xdo('windowsize', '--sync', window, *change[2:])
            if change[:2] != actual[:2]:
                xdo('windowmove', '--sync', window, *change[:2])
            assert geometry(window) == change
            if wait:
                time.sleep(1)
                check_saved(change)
        X11Window.request_close(SimpleNamespace(window=window))
        assert app.wait(timeout=15) == 0
        check_saved(change or expected)
    finally:
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == '__main__':
    assert xdo('getdisplaygeometry') == '1920 1080'
    root = Path(tempfile.mkdtemp(dir=os.environ['XDG_DATA_HOME']))
    profile = root / 'netcatty-gpui'
    profile.mkdir(mode=0o700)
    state = profile / 'window-state.json'
    env = dict(os.environ, XDG_DATA_HOME=str(root), NETCATTY_UI_TEST_PROFILE=str(profile))
    default = (260, 90, 1400, 900)
    custom = (131, 71, 1111, 675)
    moved = (349, 263, 1111, 675)
    resized = (349, 263, 1273, 759)
    launch(default, custom)
    launch(custom, moved, wait=True)
    launch(moved, resized)
    launch(resized)
    state.write_text('{"width":1060,"height":620}')
    launch((430, 230, 1060, 620))
    state.write_text('{"x":-500,"y":1024,"width":1221,"height":631}')
    launch((0, 449, 1221, 631))
    launch((0, 449, 1221, 631))
    state.write_text('{broken')
    launch(default)
