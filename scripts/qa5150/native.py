"""Operate the installed application only on a disposable hosted desktop."""
import ctypes
import os
from pathlib import Path
import subprocess
import sys
import time

from PIL import ImageGrab
import win32api
import win32con as c
import win32gui as gui
import win32process

assert os.environ['RUNNER_ENVIRONMENT'] == 'github-hosted'
assert os.environ['USERNAME'].lower() == 'runneradmin'
exe = Path(os.environ['QA5150_EXE'])
assert exe == Path(os.environ['LOCALAPPDATA']) / 'Programs/Netcatty/Netcatty.exe'
assert not (exe.parent / 'data').exists()
assert (exe.parent / 'resources/netcatty-package').is_file()
phase = sys.argv[1]
out = Path('evidence')
out.mkdir(exist_ok=True)
user = ctypes.windll.user32
user.SetProcessDPIAware()
width, height = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
print('Desktop', width, height, flush=True)
app = subprocess.Popen([exe], cwd=exe.parent)


def owned(hwnd):
    return win32process.GetWindowThreadProcessId(hwnd)[1] == app.pid and gui.IsWindowVisible(hwnd)


def check():
    assert owned(window) and gui.GetForegroundWindow() == window, 'Not foreground'
    assert gui.GetWindowRect(window) == rect


def snap(name):
    time.sleep(.8)
    check()
    im = ImageGrab.grab(bbox=rect)
    check()
    im.save(out / f'{phase}-{name}.png')
    print(name, im.size, flush=True)


def click(x, y, right=False):
    check()
    assert 0 < x < rect[2] and 0 < y < rect[3]
    win32api.SetCursorPos((x, y))
    time.sleep(.25)
    check()
    flags = (c.MOUSEEVENTF_RIGHTDOWN,c.MOUSEEVENTF_RIGHTUP) if right else (c.MOUSEEVENTF_LEFTDOWN,c.MOUSEEVENTF_LEFTUP)
    for flag in flags:
        win32api.mouse_event(flag,0,0)
        time.sleep(.08)
    time.sleep(.55)


def key(vk):
    check()
    win32api.keybd_event(vk,0,0,0)
    win32api.keybd_event(vk,0,c.KEYEVENTF_KEYUP,0)
    time.sleep(.3)


def fill(x, y, text):
    click(x,y)
    win32api.keybd_event(c.VK_CONTROL,0,0,0)
    try:
        key(ord('A'))
    finally:
        win32api.keybd_event(c.VK_CONTROL,0,c.KEYEVENTF_KEYUP,0)
    time.sleep(.15)
    check()
    for ch in text:
        gui.PostMessage(window, c.WM_CHAR, ord(ch), 1)
        time.sleep(.035)
    time.sleep(.4)


try:
    for _ in range(120):
        assert app.poll() is None, ('GPUI exited', app.returncode)
        wins = []
        gui.EnumWindows(lambda h,_: wins.append(h) if owned(h) and gui.GetWindowText(h) else None, None)
        if wins:
            break
        time.sleep(.25)
    assert wins, 'No visible GPUI window'
    window = wins[0]
    time.sleep(3)
    gui.ShowWindow(window, c.SW_RESTORE)
    gui.SetWindowPos(window, c.HWND_TOP, 0, 0, min(width, 1024), min(height-48, 720), c.SWP_SHOWWINDOW)
    time.sleep(2)
    if gui.GetForegroundWindow() != window:
        gui.SetForegroundWindow(window)
    rect = gui.GetWindowRect(window)
    print('Native PID/HWND/rect', app.pid, window, rect, flush=True)
    assert rect == (0,0,1024,720)
    snap('start')
    if phase == 'existing':
        click(580, 245, True)
        key(c.VK_END)
        key(c.VK_RETURN)
        snap('confirm')
        click(650,395)
        snap('deleted')
        click(450, 249)
        fill(736,175,'QA Edited')
        snap('edit')
        click(780,669)
        snap('edited')
    if phase != 'reverse':
        click(903, 65)
        fill(736,175,'QA Added')
        fill(736,392,'added.invalid')
        snap('editor')
        win32api.SetCursorPos((825, 454))
        time.sleep(.3)
        for _ in range(4):
            check()
            win32api.mouse_event(c.MOUSEEVENTF_WHEEL,0,0,-120)
            time.sleep(.25)
        time.sleep(.6)
        fill(735,499,'lab5150only')
        snap('credential')
        click(780,669)
        time.sleep(2)
        snap('saved')
    gui.PostMessage(window, c.WM_SYSCOMMAND, c.SC_CLOSE, 0)
    try:
        assert app.wait(8) == 0
    except subprocess.TimeoutExpired:
        assert phase == 'fresh' and not gui.IsWindowVisible(window), 'Unexpected close behavior'
        print('Fresh default minimized to tray; ending isolated process after save')
finally:
    if app.poll() is None:
        app.kill()
        app.wait(5)
