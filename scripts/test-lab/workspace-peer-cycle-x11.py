"""Exercise independent terminal windows without clicking a pane to repair focus."""
import json
from shlex import quote

from native_x11 import native_window, run_private


def exercise(binary, profile):
    archive = profile / 'session-restore.json'
    (profile / 'settings.json').write_text(json.dumps({'settings': {
        'systemPrefs': {'closeToTray': False}, 'hotkeyScheme': 'pc',
    }}))
    for close_main in (False, True):
        archive.write_text(json.dumps({'activeTabId': 'source', 'savedAtMs': 0, 'tabs': [{
            'tabId': 'source', 'title': 'Source', 'protocol': 'local',
            'address': 'localhost', 'localShell': '/bin/sh',
        }]}))
        with native_window(binary) as ui:
            main = ui.window
            ui.wait('main shell', lambda: len(ui.pty_masters()) == 1)
            ui.control('toggle button', 'Compose Bar')
            seen = {}

            def focus(window):
                ui.window = window
                ui.xdo('windowraise', window, 'windowfocus', '--sync', window)

            def check(name, chord=None):
                output = profile / f'{close_main}-{len(seen)}-{name}'
                if chord:
                    ui.key(chord)
                ui.type_text('tty > ' + quote(str(output)))
                ui.key('Return')
                ui.wait(name + ' first command', lambda: output.exists() and output.read_text().strip())
                tty = int(output.read_text().strip().split('/')[-1])
                print(ui.window, name, chord, tty, flush=True)
                if name not in seen:
                    assert tty not in seen.values(), seen
                assert seen.setdefault(name, tty) == tty, seen
                output.unlink()

            check('main')
            action = 'Copy Tab to New Window'
            ui.open_menu(153, 22, action)
            ui.click_control('menu item', action)
            ui.wait('independent shell', lambda: len(ui.pty_masters()) == 2)
            peer, = set(ui.xdo('search', '--all', '--onlyvisible', '--pid', ui.process.pid,
                               '--name', '.*').splitlines()) - {main}
            focus(peer)
            check('peer')
            for window, name in ((main, 'main'), (peer, 'peer')):
                focus(window)
                check(name)
                check(name, 'ctrl+shift+e')
                check(name + '-right', 'ctrl+alt+Right')
                check(name + '-new', 'ctrl+t')
                check(name + '-right', 'ctrl+Tab')
                check(name + '-new', 'ctrl+shift+Tab')
                check(name + '-right', 'ctrl+Tab')
            assert ui.pty_masters() == set(seen.values())
            saved = json.loads(archive.read_text())
            assert [tab['tabId'] for tab in saved['tabs']][1:] == ['source'], saved
            assert saved['activeTabId'] == 'source'
            closing, survivor, name = (main, peer, 'peer') if close_main else (peer, main, 'main')
            focus(closing)
            ui.request_close()
            expected = {tty for key, tty in seen.items() if key.startswith(name)}
            ui.wait('only survivor PTYs', lambda: ui.find_window() == survivor and ui.pty_masters() == expected)
            # Bare Xvfb has no WM to activate the remaining top-level window.
            focus(survivor)
            check(name + '-right')
            check(name, 'ctrl+alt+Left')
            ui.request_close()
            assert ui.process.wait(timeout=15) == 0

        closed = json.loads(archive.read_text())
        assert closed['activeTabId'] == 'source'
        assert [t['tabId'] for t in closed['tabs']] == [t['tabId'] for t in saved['tabs']]
        assert closed['workspaces']['source']['root'] == saved['workspaces']['source']['root']
        with native_window(binary) as ui:
            ui.wait('restored main PTYs', lambda: len(ui.pty_masters()) == 3)
            ui.control('toggle button', 'Compose Bar')
            # On cold start the last mounted local pane receives focus.
            seen.clear()
            check('restored-right')
            check('restored-left', 'ctrl+alt+Left')
            check('restored-right', 'ctrl+alt+Right')
            check('restored-new', 'ctrl+shift+Tab')
            check('restored-right', 'ctrl+Tab')
            assert ui.pty_masters() == set(seen.values())
            ui.request_close()
            assert ui.process.wait(timeout=15) == 0


if __name__ == '__main__':
    run_private(exercise, __doc__)
