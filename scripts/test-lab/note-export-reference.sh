#!/usr/bin/env bash
# Use a real stock GTK portal on an isolated X server and D-Bus session.
set -eu
here=$(cd -- "$(dirname -- "$0")" && pwd)
if [ "${1:-}" != --inside ]; then
    source_root=$(cd -- "${1:?Pass the pinned Electron source root}" && pwd)
    exec xvfb-run -a -s '-screen 0 1440x1000x24 -nolisten tcp' dbus-run-session -- bash "$0" --inside "$source_root"
fi
shift
export GTK_A11Y=atspi GTK_USE_PORTAL=1
busctl --user set-property org.a11y.Bus /org/a11y/bus org.a11y.Status IsEnabled b true
if [ -n "${NETCATTY_PORTAL_PREFIX:-}" ]; then
    libexec="$NETCATTY_PORTAL_PREFIX/usr/libexec"
    export XDG_DESKTOP_PORTAL_DIR="$NETCATTY_PORTAL_PREFIX/usr/share/xdg-desktop-portal/portals"
    "$libexec/xdg-desktop-portal-gtk" >/dev/null 2>&1 &
    gtk_pid=$!
    gdbus wait --session --timeout 10 org.freedesktop.impl.portal.desktop.gtk
    "$libexec/xdg-desktop-portal" >/dev/null 2>&1 &
    portal_pid=$!
    trap 'kill "$gtk_pid" "$portal_pid" 2>/dev/null || true' EXIT
    gdbus wait --session --timeout 10 org.freedesktop.portal.Desktop
fi
if [ "${NETCATTY_SCREEN_EXPORT:-}" = 1 ]; then
    node "$here/local-reconnect-reference.cjs" "$1" --screen-export
    exit
fi
node "$here/note-export-reference.cjs" "$1"
