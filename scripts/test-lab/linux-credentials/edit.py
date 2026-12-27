"""Use only in the disposable session launched by run.sh."""
import os
import sys
import time
from types import SimpleNamespace

import gi
from native_x11 import X11Window

gi.require_version('Atspi', '2.0')
from gi.repository import Atspi, GLib

assert os.getuid() == 65534 and os.getcwd() == '/home/lab'
pid = int(sys.argv[1])
assert os.readlink(f'/proc/{pid}/exe') in ('/tmp/lab/gpui','/tmp/lab/exit-app')
ui = X11Window(SimpleNamespace(pid=pid, poll=lambda: None), Atspi, GLib)
if sys.argv[2] in ('app-lock', 'imported-lock'):
    import subprocess
    def rejected():
        image = subprocess.check_output(['import', '-window', ui.window, 'png:-'])
        text = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '11'], input=image, stderr=subprocess.DEVNULL)
        return b'incorrect' in text.lower() and gated()

    def gated():
        return any(n.get_role_name() == 'dialog' and n.get_name() == 'Netcatty is locked' for n in ui.elements())
    for attempt in range(2):
        ui.wait('locked window', gated)
        node = ui.wait('password field', lambda: next((n for n in ui.elements() if n.get_name() == 'Enter password to unlock'), None))
        rect = node.get_component_iface().get_extents(Atspi.CoordType.WINDOW)
        ui.click(rect.x + rect.width / 2, rect.y + rect.height / 2)
        ui.key('ctrl+a')
        ui.type_text(input())
        ui.key('Return')
        if attempt == 0:
            ui.wait('incorrect password warning', rejected)
    ui.wait('authorized window', lambda: not gated())
    ui.control('button', 'jump' if sys.argv[2] == 'imported-lock' else 'Edited relay')
    ui.request_close()
    sys.exit(0)
if sys.argv[2] in ('restore','rollback','rebind','history','history-copy','history-version'):
    rollback=sys.argv[2]=='rollback'
    ui.control('button',{'restore':'jump','history':'Edited relay','history-version':'After retry'}.get(sys.argv[2],'Restored relay'))
    ui.key('ctrl+comma')
    time.sleep(1)
    import subprocess
    def settings_window():
        windows=ui.xdo('search','--onlyvisible','--pid',pid).split()
        return next((w for w in windows if 'Settings' in ui.xdo('getwindowname',w)),None)
    win=ui.wait('settings window',settings_window)
    ui.xdo('windowraise',win)
    ui.window=win
    ui.xdo('windowfocus',win)
    ui.xdo('windowsize',win,1280,800)
    master=input()
    from pathlib import Path
    import json
    path,=Path('config/netcatty/vault-backups').glob('*.json')
    original=path.read_bytes()
    replacement={} if sys.argv[2].startswith('history') else json.loads(Path('alternate').read_bytes())
    base=json.loads(original)
    replacement.update(id=base['id'],createdAt=base['createdAt'])
    while True:
        time.sleep(.5)
        im=subprocess.check_output(['convert','x:'+win,'-colorspace','gray','-contrast-stretch','1%','png:-'])
        lines=subprocess.check_output(['tesseract','stdin','stdout','tsv'],input=im,stderr=subprocess.DEVNULL).decode().splitlines()
        print('OCR', ' '.join(f'{v[11]}:{v[6]},{v[7]}' for v in (line.split('\t') for line in lines) if len(v)==12 and v[11].lower() in 'sync cloud restore history backup backups master password start setup set up enable agree understand confirm settings status local cancel key create get started providers electron native change encryption'.split()),flush=True)
        cmd=input().split()
        if not cmd:break
        for op in cmd:
            time.sleep(.35)
            if op=='finish': sys.exit()
            if op=='swap':
                path.write_text(json.dumps(replacement,separators=(',',':')))
            elif op=='undo':
                assert json.loads(path.read_bytes())==replacement
                path.write_bytes(original)
            elif op=='type': subprocess.run(['xdotool','type','--delay','65','--file','-'],input=master.encode(),check=True)
            elif ',' in op: ui.click(*map(int,op.split(',')))
            elif op=='scroll': ui.xdo('click','--repeat',5,5)
            else: ui.key(op)
    ui.control('button','jump' if rollback else 'Restored relay')
    sys.exit()
second_edit = sys.argv[2] == 'after-retry'
if sys.argv[2] == 'retry' or second_edit:
    prior = 'Edited relay' if second_edit else 'jump'
    card = ui.control('button', prior)
    rect = card.get_component_iface().get_extents(Atspi.CoordType.WINDOW)
    ui.open_menu(rect.x + rect.width / 2, rect.y + rect.height / 2, 'Edit')
    ui.click_control('menu item', 'Edit')

    def label_field():
        for node in ui.elements():
            if node.get_role_name() in ('text', 'entry'):
                if node.get_text_iface() and Atspi.Text.get_text(node, 0, -1) == prior:
                    return node.get_component_iface().get_extents(Atspi.CoordType.WINDOW)

    field = ui.wait('synthetic label', label_field)
    ui.click(field.x + field.width / 2, field.y + field.height / 2)
    ui.key('ctrl+a')
    ui.type_text('After retry' if second_edit else 'Edited relay')
    ui.click(1060, 760)
ui.control('button', {'restored':'Restored relay','after-retry':'After retry'}.get(sys.argv[2],'Edited relay'))
time.sleep(.5)
ui.request_close()
