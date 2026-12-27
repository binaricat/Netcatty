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
if [ -L "$link" ] && [ "$(readlink "$link")" = ../lib/netcatty/netcatty-gpui ]; then
    rm -- "$link"
fi
