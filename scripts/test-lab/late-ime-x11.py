"""Run in fresh private Xvfb + D-Bus with XMODIFIERS=@im=fcitx and Fcitx5 pinyin configured."""
import os
import subprocess
import sys
import time

from native_x11 import native_window, run_private


def registered():
    return '@server=fcitx' in subprocess.check_output(['xprop', '-root', 'XIM_SERVERS'], text=True)


def run(binary, profile):
    assert os.environ.get('XMODIFIERS') == '@im=fcitx' and not registered()
    with native_window(binary) as ui:
        ui.control('frame', 'Vaults')
        placeholder = 'Find a host or ssh user@hostname / ssh -p 2222 user@hostname...'
        search = ui.control('entry', placeholder)
        ui.click_control('entry', placeholder)
        ui.key('a')
        ui.wait('direct input before XIM', lambda: ui.atspi.Text.get_text(search, 0, -1) == 'a')
        ui.key('BackSpace')
        subprocess.run(['fcitx5', '-d'], check=True)
        ui.wait('Fcitx5 registration', registered)
        time.sleep(.8)
        ui.key('ctrl+space')
        ui.wait('pinyin on the existing window', lambda: subprocess.check_output(
            ['fcitx5-remote', '-n'], text=True).strip() == 'pinyin')
        for char in 'nihao':
            ui.key(char)
        ui.key('2')
        ui.wait('Chinese commit without restart', lambda: ui.atspi.Text.get_text(search, 0, -1) == '你好')


if len(sys.argv) != 4 or sys.argv[1] != '--private-session':
    sys.exit('Inside private Xvfb pass --private-session BINARY PROFILE')
run_private(run, __doc__)
