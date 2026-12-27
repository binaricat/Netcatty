"""Exercise the dual-pane built-in editor against a disposable loopback SSH server.

Set NETCATTY_EDITOR_PRODUCTION=1 for an ordinary build with a private keyring.
"""
from contextlib import nullcontext
import json
import os
from pathlib import Path
import subprocess
import time

from native_x11 import native_window, run_private


def exercise(binary, profile):
    home = profile / 'home'
    home.mkdir(mode=0o700)
    os.environ['HOME'] = str(home)
    for key in ('HOME', 'XDG_DATA_HOME', 'XDG_CONFIG_HOME', 'XDG_CACHE_HOME', 'NETCATTY_UI_TEST_PROFILE'):
        path = Path(os.environ[key])
        assert path.is_absolute() and path.resolve().is_relative_to(profile.parent.resolve()), path
    root = profile / 'server'
    root.mkdir(mode=0o700)
    keyring = nullcontext()
    if os.environ.get('NETCATTY_EDITOR_PRODUCTION') == '1':
        from desktop_copy_keyring import isolated_keyring
        os.environ.pop('NETCATTY_UI_TEST_PROFILE')
        profile = Path(os.environ['XDG_DATA_HOME']) / 'netcatty-gpui'
        profile.mkdir(mode=0o700)
        keyring = isolated_keyring()
    server = Path(__file__).resolve().with_name('editor-remote-server.cjs')
    with keyring, subprocess.Popen(['node', server], cwd=root, stdout=subprocess.PIPE, text=True) as process:
        try:
            host = json.loads(process.stdout.readline())
            assert host['hostname'] == '127.0.0.1'
            (profile / 'vault.json').write_text(json.dumps(dict(
                schemaVersion=1, payload=dict(hosts=[host], keys=[], snippets=[], syncedAt=0))))
            (profile / 'settings.json').write_text(json.dumps({'settings': {
                'fileAssociations': [{'extension': 'txt', 'opener': 'builtin-editor'}],
                'terminalSettings': {'verifyHostKeys': True},
            }}))
            with native_window(binary) as ui:
                check(ui, root)
        finally:
            process.terminate()


def check(ui, root):
    scenario = os.environ.get('NETCATTY_EDITOR_SCENARIO', '')
    narrow = scenario in ('narrow-remote', 'narrow-local')
    file = next(root.glob('*.txt'))
    gate = root / 'mode'
    events = root / 'events'
    original = 'one\r\ntwo\r\n'
    raw = b'\xef\xbb\xbf' + original.encode()
    encoding_case = scenario in ('latin1-open', 'latin1-edit', 'utf8-open', 'utf8-edit')
    if encoding_case:
        codec, action = scenario.split('-')
        original = 'café\r\nniño\r\n'
        raw = original.encode(codec)
        file.write_bytes(raw)
    before = file.stat()

    def box(node):
        return node.get_component_iface().get_extents(ui.atspi.CoordType.WINDOW)

    def menu(node, action):
        rect = box(node)
        ui.open_menu(rect.x + rect.width // 2, rect.y + rect.height // 2, action)
        ui.click_control('menu item', action)

    def document(suffix):
        return next((n for n in ui.elements() if n.get_role_name() == 'entry' and n.get_text_iface()
                     and ui.atspi.Text.get_text(n, 0, -1) == original + suffix and box(n).width), None)

    def frame(node):
        while node and node.get_role_name() not in ('frame', 'window', 'application'):
            node = node.get_parent()
        return node

    def receipt(path, *parts, suffix='A'):
        def read():
            matches = [n for n in ui.elements() if path in (n.get_name() or '')
                       and all(part in n.get_name() for part in parts)]
            if not matches:
                return None
            owner = frame(document(suffix))
            assert owner and owner.get_role_name() != 'application'
            assert all(frame(n) == owner and box(n).width > 0 for n in matches)
            return matches[0].get_name()
        print('receipt:', ui.wait(f'editor receipt for {path}', read), flush=True)

    def title(name):
        # The painted asterisk isn't exposed to AT-SPI. Compare with the same
        # window's clean and edited title, excluding the adjacent error text.
        shot = root / (name + '.png')
        subprocess.run(['import', '-window', ui.window, shot], check=True)
        if out := os.environ.get('NETCATTY_EDITOR_CAPTURE'):
            (Path(out) / shot.name).write_bytes(shot.read_bytes())
        if detached:
            return ui.xdo('getwindowname', ui.window)
        crop = '80x20+12+42' if tab else '80x20+141+87'
        return subprocess.check_output(['convert', shot, '-crop', crop, '+repage', '-format', '%#', 'info:'])

    def choose_encoding(label, value):
        prior = paths.read_bytes()
        ui.click_control(None, 'More')
        ui.click_control(None, label)
        ui.click_control(None, value)
        ui.wait('encoding menu closed', lambda: not ui.find(None, label))
        if label == 'Text Encoding':
            assert paths.read_bytes() == prior
            print('text encoding:', value, 'no directory or file opened', flush=True)

    menu(ui.control(None, 'Q62'), 'Open SFTP')
    ui.click_control(None, 'Add and continue')
    name = file.name
    if encoding_case:
        # The same C3 A9 bytes spell é in UTF-8 and 茅 in GB18030.
        ui.control(None, 'é.txt')
        paths = root / 'paths'
        initial = paths.read_bytes().splitlines()
        assert initial and all(line == b'list /' for line in initial), initial
        if scenario == 'latin1-open':
            choose_encoding('Text Encoding', 'ISO-8859-1')
        # Open tests the selected Latin-1 and default UTF-8 across a relist.
        choose_encoding('Filename Encoding', 'GB18030')
        name = '茅.txt'
        ui.control(None, name)
        relisted = initial + [b'list /']
        assert paths.read_bytes().splitlines() == relisted, paths.read_bytes()
        if action == 'edit':
            choose_encoding('Text Encoding', 'ISO-8859-1')
            if codec == 'utf8':
                choose_encoding('Text Encoding', 'UTF-8')
        assert not ui.find(None, 'é.txt')
        assert paths.read_bytes().splitlines() == relisted, paths.read_bytes()
    menu(ui.control(None, name), action.title() if encoding_case else 'Open')
    ui.wait('CRLF document', lambda: document(''))
    tab = os.environ.get('NETCATTY_EDITOR_TAB')
    detached = narrow or scenario in ('hidden-key', 'hidden-button', 'hidden-local')
    if detached:
        main = ui.window
        ui.click_control(None, 'Open in editor window')
        ui.window = ui.wait('editor window', lambda: next((wid for wid in ui.xdo(
            'search', '--onlyvisible', '--pid', ui.process.pid).split()
            if wid != main and file.name in ui.xdo('getwindowname', wid)), None))
        ui.control(None, 'Dock to main window')
        ui.xdo('windowunmap', main)
        ui.xdo('windowfocus', '--sync', ui.window)
    elif tab:
        ui.click_control(None, 'Maximize')
        ui.control('page tab', name)
    ui.control(None, 'Save to Remote')
    time.sleep(.3)
    assert file.read_bytes() == raw
    clean = title('initial')
    rect = box(document(''))
    ui.click(rect.x + 28, rect.y + 10)
    ui.key('ctrl+End')
    ui.type_text('A')
    ui.wait('full draft', lambda: document('A'))
    time.sleep(.2)
    edited = title('edited')
    assert clean != edited
    if tab or scenario == 'hidden-button':
        ui.click_control(None, 'Save to Remote')
    else:
        ui.key('ctrl+s')
    ui.control(None, 'SFTP cannot safely replace this file. Save a new copy.')
    ui.control(None, 'Save Local Copy…')
    assert title('blocked') == edited and not events.exists()
    assert file.read_bytes() == raw and file.stat().st_ino == before.st_ino and file.stat().st_mode == 0o100640

    def local_picker(path):
        ui.xdo('windowfocus', '--sync', ui.window)
        ui.click_control(None, 'Save Local Copy…')
        dialog = ui.wait('local picker', lambda: next((wid for wid in ui.xdo(
            'search', '--onlyvisible', '--name', '.*').split()
            if ui.xdo('getwindowname', wid) == 'Save File'), None))
        ui.xdo('windowfocus', '--sync', dialog)
        time.sleep(.5)
        if path is not None:
            ui.xdo('key', 'ctrl+a')
            ui.xdo('type', '--delay', 1, str(path) if narrow else path.name)
            ui.xdo('key', 'Return')
        return dialog

    if encoding_case:
        dest = Path(os.environ['HOME']) / 'snapshot.txt'
        local_picker(dest)
        receipt(str(dest), 'Copy saved. Original unchanged.')
        assert dest.read_bytes() == raw + b'A' and dest.stat().st_mode == 0o100600
        ui.xdo('windowfocus', '--sync', ui.window)
        gate.write_text('ok')
        ui.click_control(None, 'Save as .copy')
        receipt('/' + name + '.copy', 'Copy saved. Original unchanged.')
        copy = root / 'é.txt.copy'
        assert copy.read_bytes() == raw + b'A' and copy.stat().st_mode == 0o100600
        assert document('A') and title('saved') == edited
        print('source:', raw.hex(), 'copy:', copy.read_bytes().hex(), flush=True)
        rect = box(document('A'))
        ui.click(rect.x + 28, rect.y + 10)
        ui.key('ctrl+End')
        subprocess.run(['xclip', '-selection', 'clipboard'], input='中'.encode(), check=True)
        ui.key('ctrl+v')
        ui.wait('Unicode draft', lambda: document('A中'))
        extra = dest.with_name('unicode.txt')
        local_picker(extra)
        ui.xdo('windowfocus', '--sync', ui.window)
        if codec == 'latin1':
            error = "Cannot represent '中' in ISO-8859-1"
            receipt(str(extra), error, suffix='A中')
            assert not extra.exists()
            ui.click_control(None, 'Save as .copy')
            ui.wait('remote encoding error', lambda: any((n.get_name() or '').endswith(error) for n in ui.elements()))
        else:
            receipt(str(extra), 'Copy saved. Original unchanged.', suffix='A中')
            assert extra.read_bytes() == raw + b'A\xe4\xb8\xad'
        assert document('A中') and title('unicode') == edited
        assert copy.read_bytes() == dest.read_bytes() == raw + b'A'
        assert events.read_text().splitlines() == ['ok é.txt.copy', 'write', 'close']
        # Open also refreshes the directory asynchronously; Edit only reads the file.
        requests = paths.read_bytes().splitlines()
        print('paths:', requests, flush=True)
        assert [r for r in requests if r != b'list /'] == [b'open /\xc3\xa9.txt', b'open /\xc3\xa9.txt.copy']
        assert file.read_bytes() == raw and file.stat().st_ino == before.st_ino and file.stat().st_mode == 0o100640
        return

    def resize(width):
        height = 680 if width == 960 else 480
        ui.xdo('windowsize', ui.window, width, height)
        time.sleep(.3)
        assert f'{width}x{height}' in ui.xdo('getwindowgeometry', ui.window)
        for label in ['Save as .copy', 'Save Local Copy…']:
            button = box(ui.control(None, label))
            assert 0 <= button.x < button.x + button.width <= width, (label, button.x, button.width)
            assert 0 <= button.y < button.y + button.height <= height

    def check_layout(label):
        for width in [360, 640, 960]:
            resize(width)
            body = box(ui.wait('visible draft', lambda: document('A')))
            print(label, width, 'body', body.y, body.height, flush=True)
            assert body.height >= 200 and title(f'{label}-{width}') == edited
            ui.click_control(None, 'Path')
            time.sleep(.25)
            expanded = box(document('A'))
            assert 0 < expanded.y - body.y <= 73 and expanded.height >= 120
            title(f'{label}-{width}-path')
            if scenario == 'narrow-local':
                ui.xdo('mousemove', '--window', ui.window, 100, expanded.y - 20,
                       'click', '--repeat', 24, '--delay', 15, 5)
                time.sleep(.25)
                title(f'{label}-{width}-end')
            ui.click_control(None, 'Path')
            ui.wait('path collapsed', lambda: box(document('A')).y == body.y)
        resize(360)

    if narrow:
        resize(360)
        assert title('blocked-360') == edited
    if scenario in ('hidden-local', 'narrow-local'):
        dest = Path(os.environ['HOME']) / 'snapshot.txt'
        if narrow:
            parent = dest.parent.joinpath(*[f'project{i}' + 'abcdef0123' * 9 for i in range(15)])
            leaf = 'end-snapshot.txt'
            dest = parent / ('z' * (1701 - len(str(parent)) - len(leaf) - 2)) / leaf
            assert len(str(dest)) == 1701
            dest.parent.mkdir(parents=True)
        conflict = dest.with_name('end-existing.txt' if narrow else 'existing.txt')
        conflict.write_bytes(b'other writer')
        conflict.chmod(0o640)
        inode = conflict.stat().st_ino
        for path in ((dest, conflict) if narrow else (None, dest, conflict)):
            dialog = local_picker(path)
            if path is None:
                ui.xdo('key', 'Escape')
                ui.wait('picker cancelled', lambda: dialog not in ui.xdo('search', '--onlyvisible', '--name', '.*').split())
                assert not (dest.parent / 'draft.txt').exists()
            else:
                if path == conflict:
                    # Even confirming the GTK picker must not overwrite the fixture.
                    pid = ui.xdo('getwindowpid', dialog)
                    # GTK also opens a transient completion list while typing long paths.
                    confirm = ui.wait('GTK confirmation', lambda: next((wid for wid in ui.xdo(
                        'search', '--onlyvisible', '--pid', pid).split() if wid != dialog and
                        '_NET_WM_WINDOW_TYPE_DIALOG' in subprocess.check_output(
                            ['xprop', '-id', wid, '_NET_WM_WINDOW_TYPE'], text=True)), None))
                    ui.xdo('windowfocus', '--sync', confirm)
                    ui.xdo('key', 'alt+r')
                    receipt(str(path), 'Choose a new file')
                else:
                    receipt(str(path), 'Copy saved. Original unchanged.')
                assert dest.read_bytes() == raw + b'A' and dest.stat().st_mode == 0o100600
                if narrow:
                    check_layout(path.stem)
            assert conflict.read_bytes() == b'other writer' and conflict.stat().st_ino == inode
            assert conflict.stat().st_mode == file.stat().st_mode == 0o100640 and file.stat().st_ino == before.st_ino
            assert file.read_bytes() == raw and not events.exists() and title(path.stem if path else 'cancel') == edited
            print('local', path, 'dirty: True')
        return
    # A different writer updates the original after the editor has loaded it.
    file.write_bytes(b'X' * len(raw))
    prior = {}
    modes = ['ok', 'race', 'fail', 'close'] if narrow else [
        'ok', 'race', 'retry', 'deny', 'unsafe', 'fail', 'retry2', 'corrupt', 'close', 'drop']
    for mode in modes:
        events.write_text('')
        gate.write_text(mode)
        ui.click_control(None, 'Save as .copy')
        op, name = ui.wait('exclusive OPEN', lambda: events.read_text()).splitlines()[0].split()
        assert op == mode and name not in prior
        assert (name == file.name + '.copy') == (mode == 'ok')
        copy = root / name
        if mode in ('ok', 'retry', 'retry2'):
            receipt('/' + name, 'Copy saved. Original unchanged.')
        elif mode in ('race', 'deny'):
            reason = 'File exists' if mode == 'race' else 'Permission denied'
            receipt('/' + name, reason)
        else:
            reason = 'Writing the copy failed' if mode == 'fail' else 'Remote copy not confirmed'
            receipt('/' + name, reason, 'may be incomplete', 'Check the file before retrying')
        if detached:
            assert ui.xdo('search', '--onlyvisible', '--pid', ui.process.pid).split() == [ui.window]
        time.sleep(.25)
        ops = events.read_text().splitlines()[1:]
        assert ops == ([] if mode in ('race', 'deny') else ['close'] if mode == 'unsafe' else ['write', 'close'])
        assert file.read_bytes() == b'X' * len(raw) and file.stat().st_ino == before.st_ino
        ui.wait(f'full draft after {mode}', lambda: document('A'))
        assert file.stat().st_mode == 0o100640 and title(mode) == edited
        if narrow:
            check_layout(mode)
        if mode == 'deny':
            assert not copy.exists()
        else:
            expected = {'race': b'other writer', 'unsafe': b'', 'fail': raw[:5]}.get(mode, raw + b'A')
            permissions = {'race': 0o100640, 'unsafe': 0o100644}.get(mode, 0o100600)
            prior[name] = (expected, permissions, copy.stat().st_ino)
        for path, snapshot in prior.items():
            p = root / path
            assert (p.read_bytes(), p.stat().st_mode, p.stat().st_ino) == snapshot
        print(mode, prior.get(name), ops, 'dirty: True', flush=True)


run_private(exercise, 'NODE_PATH=<Electron>/node_modules python3 editor-remote-save-x11.py <binary>')
