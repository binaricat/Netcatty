"""Move a running terminal without clicking its content to repair keyboard focus."""
import json
import os
from pathlib import Path
import runpy
from shlex import quote
import subprocess

from native_x11 import native_window, run_private

focus_popup = runpy.run_path(str(Path(__file__).with_name('local-reconnect-x11.py')))['focus_popup']


def exercise(binary, profile):
    # The ordinary binary reads XDG data; ui-tests uses the explicit profile.
    os.environ['XDG_DATA_HOME'] = str(profile)
    profile = profile / 'netcatty-gpui'
    profile.mkdir(mode=0o700)
    os.environ['NETCATTY_UI_TEST_PROFILE'] = str(profile)
    archive = profile / 'session-restore.json'
    tabs = [{'tabId': name, 'title': name, 'protocol': 'local', 'address': 'localhost',
             'localShell': '/bin/sh'} for name in ('Source', 'Other')]
    archive.write_text(json.dumps({'tabs': tabs, 'activeTabId': 'Source', 'savedAtMs': 0}))
    (profile / 'settings.json').write_text(json.dumps({'settings': {'hotkeyScheme': 'pc'}}))
    with native_window(binary) as ui:
        ui.control('toggle button', 'Compose Bar')
        ui.wait('two local sessions', lambda: len(ui.pty_masters()) == 2)
        masters = ui.pty_masters()
        jobs = {}
        expected = {}

        def record(name, start):
            path = quote(str(profile / name))
            ui.type_text(f'p={path}; echo $$ > "$p.pid"; tty > "$p.tty"; seq {start} {start+99}; '
                         'stty raw -echo; tee "$p.keys"; stty sane')
            ui.key('Return')
            ui.wait(name + ' recorder', (profile / (name + '.keys')).exists)
            shell = (profile / (name + '.pid')).read_text().strip()
            child, = Path(f'/proc/{shell}/task/{shell}/children').read_text().split()
            tty = (profile / (name + '.tty')).read_text().strip()
            jobs[name] = (shell, child, tty)
            expected[name] = b''

        def send(name, key):
            ui.key(key)
            expected[name] += key.encode()

            def received():
                actual = {k: (profile / (k + '.keys')).read_bytes() for k in expected}
                assert all(expected[k].startswith(v) for k, v in actual.items()), (expected, actual)
                return actual == expected

            ui.wait(f'{key} reached {name}', received)
            assert ui.pty_masters() == masters
            for shell, child, tty in jobs.values():
                assert Path(f'/proc/{shell}/task/{shell}/children').read_text().split() == [child]
                assert Path(f'/proc/{child}/comm').read_text().strip() == 'tee'
                assert str(Path(f'/proc/{child}/fd/0').readlink()) == tty

        def check_history():
            # A 920x580 popup shows fewer than 30 rows. Include the off-screen prefix
            # and this step's live echo so stale clipboard data cannot pass.
            lines = [str(i) for i in range(1001, 1101)] + [expected['Source'].decode()]

            def copied():
                ui.key('ctrl+shift+a')
                ui.key('ctrl+shift+c')
                result = subprocess.run(['xclip', '-selection', 'clipboard', '-out'],
                                        text=True, capture_output=True, timeout=3)
                return result.stdout.rstrip().splitlines()[-len(lines):] == lines

            ui.wait('complete source scrollback and live echo', copied)

        def focus(window):
            ui.window = window
            ui.xdo('windowraise', window, 'windowfocus', '--sync', window)

        record('Source', 1001)
        send('Source', 'a')
        check_history()
        ui.key('ctrl+Tab')
        record('Other', 2001)
        send('Other', 'a')
        assert {int(tty.split('/')[-1]) for _, _, tty in jobs.values()} == masters
        ui.key('ctrl+shift+Tab')
        for mode in ('dock', 'close', 'background'):
            action = 'Move Tab to New Window'
            ui.open_menu(152, 20, action)
            ui.click_control('menu item', action)
            main = focus_popup(ui)
            popup = ui.window
            send('Source', 'b')
            focus(main)
            send('Other', 'd')
            focus(popup)
            send('Source', 'e')
            check_history()
            if mode == 'dock':
                ui.click(835, 17)  # Dock to Main Window in the 920px titlebar.
            else:
                ui.request_close()
            ui.wait('popup removed', lambda: ui.find_window() == main)
            focus(main)
            send('Source' if mode == 'dock' else 'Other', 'f')
            if mode != 'dock':
                ui.key('ctrl+shift+Tab')
                send('Source', 'g')
            check_history()
            if mode != 'dock':
                ui.key('ctrl+Tab')
                send('Other', 'h')
            print(mode, jobs, expected, flush=True)


if __name__ == '__main__':
    run_private(exercise, __doc__)
