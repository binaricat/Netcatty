"""Run inside a private Xvfb + D-Bus session with Fcitx5 classic UI and pinyin."""
import json
import re
import subprocess
import sys
import time

from native_x11 import native_window, run_private


def run(binary, profile):
    result = profile / 'input'
    tab = dict(tabId='test', title='test', protocol='local', address='localhost',
               localShell='/bin/bash', localStartDir=str(profile),
               localShellArgs=['--noprofile', '--norc', '-c',
                               'printf "prompt> "; read -r a; echo; read -r b; printf "%s:%s" "$a" "$b" > input; sleep 10'])
    (profile / 'settings.json').write_text(json.dumps({'settings': {'hotkeyScheme': 'pc'}}))
    (profile / 'session-restore.json').write_text(json.dumps(dict(
        tabs=[tab], activeTabId='test', workspaces={}, savedAtMs=0)))
    with native_window(binary) as ui:
        ui.wait('pty', ui.pty_masters)
        ui.click(400, 300)
        time.sleep(.8)
        ui.key('ctrl+space')
        time.sleep(.5)
        positions = []
        for n, key in enumerate([None, None, 'ctrl+equal', 'ctrl+0']):
            if key:
                ui.key(key)
            if n == 1:
                ui.key('Return')
                ui.type_text('1234567890' * 4)
            time.sleep(.5)
            subprocess.run(['fcitx5-remote', '-o'], check=True)
            time.sleep(.4)
            for char in 'nihao':
                ui.key(char)
            time.sleep(.6)
            subprocess.run(['import', '-window', 'root', f'spot{n}.png'], check=True)
            tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
            match = re.search(r'"Fcitx5 Input Window".*?\b(\d+)x\d+\+(\d+)\+(\d+)', tree)
            assert match, tree
            width, x, y = map(int, match.groups())
            print(n, width, x, y, flush=True)
            assert width > 100, 'Expected candidates, not the language indicator'
            positions.append((x, y))
            ui.key('Escape' if n < 3 else '2')
            time.sleep(.4)
            subprocess.run(['fcitx5-remote', '-c'], check=True)
            time.sleep(.5)
        subprocess.run(['import', '-window', 'root', 'spot4.png'], check=True)
        ui.key('Return')
        ui.wait('PTY input', result.exists)
        assert result.read_text() == ':' + '1234567890' * 4 + '你好', result.read_bytes()
        prompt, moved, zoomed, reset = positions
        assert moved[0] > prompt[0] and moved[1] > prompt[1], positions
        assert zoomed[0] > moved[0] and zoomed[1] > moved[1], positions
        assert reset == moved, positions
        print('Three cancellations, one Chinese commit and four candidate positions passed.')


if len(sys.argv) != 4 or sys.argv[1] != '--private-session':
    sys.exit('Start Fcitx5 inside private Xvfb first, then pass --private-session BINARY PROFILE')
run_private(run, __doc__)
