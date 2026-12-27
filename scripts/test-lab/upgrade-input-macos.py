"""Run on an exclusive desktop. Check the AX owner before posting system mouse events."""
import ctypes as c
import mmap
import os
import subprocess
import sys
import time

ax = c.CDLL('/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices')
ptr, integer = c.c_void_p, c.c_int


class Point(c.Structure):
    _fields_ = [('x', c.c_double), ('y', c.c_double)]


def bind(name, result, *args):
    fn = getattr(ax, name)
    fn.restype, fn.argtypes = result, args
    return fn


app = bind('AXUIElementCreateApplication', ptr, integer)
attribute = bind('AXUIElementCopyAttributeValue', integer, ptr, ptr, c.POINTER(ptr))
press = bind('AXUIElementPerformAction', integer, ptr, ptr)
count = bind('CFArrayGetCount', c.c_long, ptr)
item = bind('CFArrayGetValueAtIndex', ptr, ptr, c.c_long)
string = bind('CFStringCreateWithCString', ptr, ptr, c.c_char_p, integer)
mouse = bind('CGEventCreateMouseEvent', ptr, ptr, integer, Point, integer)
post = bind('CGEventPost', None, integer, ptr)
release = bind('CFRelease', None, ptr)


def read(element, key):
    value = ptr()
    name = string(None, key, 0x08000100)
    error = attribute(element, name, c.byref(value))
    release(name)
    if error or not value:
        raise RuntimeError((key, error))
    return value


def drive(pid, action, *coords):
    if os.getpgid(pid) != pid or subprocess.check_output(
        ['/bin/ps', '-o', 'ppid=', '-p', str(pid)], text=True
    ).strip() != str(probe.pid):
        raise RuntimeError('not an isolated probe child')
    if action in ('confirm', 'repeat-confirm'):
        if not signed:
            raise RuntimeError('unexpected confirmation')
        window = read(app(pid), b'AXFocusedWindow')
        button = read(window, b'AXDefaultButton')
        title = read(button, b'AXTitle')
        equal = bind('CFEqual', c.c_bool, ptr, ptr)
        if not any(equal(title, string(None, text.encode(), 0x08000100))
                   for text in ('Restart to Update', '重启并更新', '重新啟動並更新')):
            raise RuntimeError('unexpected default action')
        result = press(button, string(None, b'AXPress', 0x08000100))
        print('AXPress restart confirmation:', result, flush=True)
        if result:
            raise RuntimeError(result)
        if action == 'repeat-confirm':
            # Never re-resolve the default button after the original sheet has closed.
            again = press(button, string(None, b'AXPress', 0x08000100))
            print('AXPress same confirmation again:', again, flush=True)
        return
    if action == 'tray':
        # The status item is registered asynchronously after tray installation.
        application = app(pid)
        for attempt in range(10):
            try:
                extras = read(application, b'AXExtrasMenuBar')
                break
            except RuntimeError as error:
                if error.args[0][1] != -25212 or attempt == 9:
                    raise
                time.sleep(0.05)
        children = read(extras, b'AXChildren')
        if count(children) != 1:
            raise RuntimeError('expected exactly one status item')
        result = press(item(children, 0), string(None, b'AXPress', 0x08000100))
        print('AXPress status item:', result, flush=True)
        if result:
            raise RuntimeError(result)
        return
    point = Point(*map(float, coords))
    if action.startswith('sys-'):
        application = app(pid)
        set_attribute = bind('AXUIElementSetAttributeValue', integer, ptr, ptr, ptr)
        set_attribute(application, string(None, b'AXFrontmost', 0x08000100), ptr.in_dll(ax, 'kCFBooleanTrue'))
        windows = read(application, b'AXWindows')
        for index in range(count(windows)):
            window = item(windows, index)
            title = read(window, b'AXTitle')
            if bind('CFEqual', c.c_bool, ptr, ptr)(title, string(None, b'netcatty Settings', 0x08000100)):
                press(window, string(None, b'AXRaise', 0x08000100))
                if signed and (not actions or actions[-1] == 'quit'):
                    # Keep the fixture clear of centered system alerts. Never dismiss them.
                    origin = Point()
                    value = bind('AXValueGetValue', c.c_bool, ptr, integer, ptr)
                    if not value(read(window, b'AXPosition'), 1, c.byref(origin)):
                        raise RuntimeError('cannot measure settings window')
                    moved = Point(2 * origin.x, origin.y)
                    position = bind('AXValueCreate', ptr, integer, ptr)(1, c.byref(moved))
                    if set_attribute(window, string(None, b'AXPosition', 0x08000100), position):
                        raise RuntimeError('cannot place probe window')
                    time.sleep(0.2)
                    if not value(read(window, b'AXPosition'), 1, c.byref(moved)):
                        raise RuntimeError('cannot verify settings position')
                    point.x += moved.x - origin.x
                    point.y += moved.y - origin.y
                break
    check_target(pid, point)
    send_mouse(5, point)
    time.sleep(0.1)
    check_target(pid, point)
    send_mouse(1, point)
    send_mouse(2, point)


def check_target(pid, point):
    hit = ptr()
    owner = integer()
    system = bind('AXUIElementCreateSystemWide', ptr)()
    lookup = bind('AXUIElementCopyElementAtPosition', integer, ptr, c.c_float, c.c_float, c.POINTER(ptr))
    get_pid = bind('AXUIElementGetPid', integer, ptr, c.POINTER(integer))
    for _ in range(8):
        if not lookup(system, point.x, point.y, c.byref(hit)) and hit:
            matched = not get_pid(hit, c.byref(owner)) and owner.value == pid
            release(hit)
            if matched:
                break
        time.sleep(0.04)
    else:
        raise RuntimeError(f'probe window is not on top (AX owner PID {owner.value})')
    release(system)


def send_mouse(kind, point):
    event = mouse(None, kind, point, 0)
    bind('CGEventSetIntegerValueField', None, ptr, integer, c.c_int64)(event, 1, 1)
    post(0, event)
    release(event)


if not bind('AXIsProcessTrusted', c.c_bool)() or not bind('CGPreflightPostEventAccess', c.c_bool)():
    sys.exit('Accessibility or event posting unavailable')
interrupt = sys.argv[2:] == ['--interrupt']
signed = interrupt or sys.argv[2:] == ['--signed']
environment = dict(os.environ, NC_PROBE_SYSTEM_INPUT='1')
environment.pop('NC_PROBE_SIGNED', None)
expected = ['sys-auto-update', 'sys-check-update']
if interrupt:
    environment['NC_PROBE_SIGNED'] = 'interrupt'
    expected += ['sys-check-update'] + ['sys-download-update'] * 3
    expected += ['sys-install-update', 'confirm', 'tray', 'quit']
    expected += ['sys-check-update', 'sys-download-update', 'sys-install-update', 'repeat-confirm']
elif signed:
    environment['NC_PROBE_SIGNED'] = '1'
    expected += ['sys-check-update', 'sys-download-update', 'sys-download-update', 'sys-install-update', 'confirm']
else:
    expected += ['tray', 'quit'] * 3
with open(sys.argv[1], 'rb') as binary, mmap.mmap(binary.fileno(), 0, access=mmap.ACCESS_READ) as data:
    if interrupt and data.find(b'NC_PROBE_RETRY') < 0:
        sys.exit('Expected interruption probe build')
    if signed and data.find(b'NC_PROBE_SIGNED') < 0:
        sys.exit('Expected signed-update-probe build')
    if any(data.find(tag) < 0 for tag in (b'--upgrade-window-probe', b'NC_PROBE_SYSTEM_INPUT')):
        sys.exit('Expected the ui-tests probe binary')
actions = []
with subprocess.Popen([sys.argv[1], '--upgrade-window-probe'], stdout=subprocess.PIPE,
                      text=True, env=environment) as probe:
    for line in probe.stdout:
        print(line.rstrip(), flush=True)
        if line.startswith('AX '):
            _, child, *args = line.split()
            if args[0] != expected[len(actions)]:
                raise RuntimeError('unexpected probe action')
            drive(int(child), *args)
            actions.append(args[0])
    if probe.wait() or actions != expected:
        sys.exit('Incomplete system input run')
