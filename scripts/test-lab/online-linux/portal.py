"""Synthetic service only. All recovery decisions come from the Rust process."""
import os
from pathlib import Path
import subprocess
import sys

if (sys.flags.optimize or os.environ.get('DBUS_SESSION_BUS_ADDRESS', '').split(',')[0] != f'unix:path={Path.cwd()}/bus'
        or os.readlink('/proc/self/ns/net') == os.environ.get('PARENT_NET', os.readlink('/proc/self/ns/net'))
        or Path.cwd() != Path(os.environ['XDG_RUNTIME_DIR']) or Path.cwd().parent != Path('/dev/shm')):
    raise SystemExit('Use run.py with a private bus and network namespace')

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

NAME = 'org.freedesktop.portal.Desktop'
IFACE = 'org.freedesktop.portal.NetworkMonitor'
samples = []


class Portal(dbus.service.Object):
    available = True
    version_reads = 0

    @dbus.service.method('org.freedesktop.DBus.Properties', in_signature='ss', out_signature='v')
    def Get(self, interface, key):
        self.version_reads += 1
        return dbus.UInt32(self.version)

    @dbus.service.method('org.freedesktop.DBus.Properties', in_signature='s', out_signature='a{sv}')
    def GetAll(self, interface):
        self.version_reads += 1
        return {'version': dbus.UInt32(self.version)}

    @dbus.service.method(IFACE, out_signature='b')
    def GetAvailable(self):
        samples.append(self.available)
        if self.available is None:
            raise dbus.exceptions.DBusException('Synthetic failure', name='org.freedesktop.DBus.Error.Failed')
        return self.available

    @dbus.service.signal(IFACE, signature='')
    def changed(self):
        pass


def start(version=3):
    bus = dbus.SessionBus(private=True)
    bus.set_exit_on_disconnect(False)
    portal = Portal(bus, '/org/freedesktop/portal/desktop')
    portal.version = version
    assert bus.request_name(NAME) == dbus.bus.REQUEST_NAME_REPLY_PRIMARY_OWNER
    print('owner', bus.get_unique_name())
    return bus, portal


def pump(ms=180):
    loop = GLib.MainLoop()
    GLib.timeout_add(ms, loop.quit)
    loop.run()


def exercise(probe, bus, portal):
    def take(expected=False, command='take'):
        print(command, file=probe.stdin, flush=True)
        event, refs = probe.stdout.readline().split()
        assert event == str(expected).lower(), (samples, event, expected)
        return int(refs)

    def emit(value):
        count = len(samples)
        portal.available = value
        portal.changed()
        pump()
        assert samples[count:] == [value], samples

    if portal is None:
        pump(600)
        assert not samples and take() == 3
        old_bus, old = start(version=1)
        pump(500)
        for value in (False, True):
            old.available = value
            old.changed()
            pump()
            assert old.version_reads and not samples and take() == 3
        old_bus.close()
        pump()
        bus, portal = start(version=2)
        pump(500)
        assert samples == [True] and take() == 3
        # An error breaks continuity and also invalidates a queued recovery.
        for value in (False, None, True):
            emit(value)
            take()
        emit(False)
        emit(True)
        emit(None)
        take()
        emit(True)
        take()
        emit(False)
        emit(True)
        take(True)
        take()
        emit(None)
        take(command='drop')
        pump()
        count = len(samples)
        assert take() == 1
        portal.available = True
        portal.changed()
        pump(350)
        assert len(samples) == count and take() == 1
        bus.close()
        return

    pump(600)
    assert samples == [True] and take() == 3
    for state, expected in [(True, False), (False, False), (False, False),
                            (True, True), (True, False)]:
        emit(state)
        take(expected)
        take()
    emit(False)
    emit(True)
    emit(True)
    take(True)
    take()
    emit(False)
    bus.close()
    pump()
    count = len(samples)
    new_bus, new_portal = start()
    pump(500)
    assert samples[count:] == [True]
    take()
    portal = new_portal
    emit(False)
    emit(True)
    take(True)
    take()
    take(command='drop')
    pump()
    assert take() == 1
    for value in [False, True]:
        portal.available = value
        portal.changed()
        pump(350)
    assert len(samples) == 13 and take() == 1
    new_bus.close()


DBusGMainLoop(set_as_default=True)
degraded = sys.argv[1:] == ['--degraded']
if degraded:
    control = dbus.SessionBus(private=True)
    control.set_exit_on_disconnect(False)
    assert not control.name_has_owner(NAME) and NAME not in control.list_activatable_names()
    control.close()
    bus, initial = None, None
else:
    bus, initial = start()
with subprocess.Popen(['./probe'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as child:
    exercise(child, bus, initial)
assert child.returncode == 0
if degraded:
    print('PASS: missing → v1 → v2, failed reads, recovery, Drop', samples)
else:
    print('PASS: 13 reads, baseline, duplicates, recovery, burst, restart, Drop')
