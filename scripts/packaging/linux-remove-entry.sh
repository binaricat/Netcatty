#!/bin/sh
# Only remove our own direct entry on final uninstall. During a native update
# or rollback to Electron, the incoming package controls the entry link.
set -eu
case "${1:-}" in
    0|remove|purge) ;;
    # Arch post_remove receives the removed version rather than a count.
    [0-9]*.[0-9]*) ;;
    *) exit 0 ;;
esac
link=/usr/bin/netcatty
if [ -d /usr/bin ] && [ ! -L /usr/bin ] &&
   [ "$(stat -c '%u' /usr/bin)" = 0 ] &&
   [ "$((0$(stat -c '%a' /usr/bin) & 022))" -eq 0 ] &&
   [ -L "$link" ] && [ "$(stat -c '%u' "$link")" = 0 ]; then
    case "$(readlink "$link")" in
        ../lib/netcatty/netcatty|../lib/netcatty/netcatty-gpui)
            rm -- "$link" ;;
    esac
fi

# During rollback the incoming Electron package owns this path. Remove only
# our exact direct restart link on final uninstall, never an old regular
# executable or an unexpected directory/target.
legacy=/opt/Netcatty
if [ -d /opt ] && [ ! -L /opt ] && [ "$(stat -c '%u' /opt)" = 0 ] &&
   [ "$((0$(stat -c '%a' /opt) & 022))" -eq 0 ] &&
   [ -d "$legacy" ] && [ ! -L "$legacy" ] &&
   [ "$(stat -c '%u' "$legacy")" = 0 ] &&
   [ "$((0$(stat -c '%a' "$legacy") & 022))" -eq 0 ] &&
   [ -L "$legacy/netcatty" ] && [ "$(stat -c '%u' "$legacy/netcatty")" = 0 ]; then
    case "$(readlink "$legacy/netcatty")" in
        /usr/lib/netcatty/netcatty-legacy-relauncher|/usr/lib/netcatty/netcatty-gpui)
            rm -- "$legacy/netcatty" ;;
    esac
fi
