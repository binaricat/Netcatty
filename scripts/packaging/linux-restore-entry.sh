#!/bin/sh
# Electron's legacy postrm/postun uses update-alternatives --remove and can
# delete the package's new direct symlink after the native payload is unpacked.
# Restore only a missing package entry; never overwrite another file or link.
set -eu
link=/usr/bin/netcatty
target=../lib/netcatty/netcatty-gpui
if [ ! -x /usr/lib/netcatty/netcatty-gpui ]; then
    echo 'Netcatty: installed native executable is missing' >&2
    exit 1
fi
if [ -L "$link" ]; then
    if [ "$(readlink "$link")" = "$target" ]; then
        exit 0
    fi
elif [ ! -e "$link" ]; then
    # No force flag: a concurrent creator must not be overwritten either.
    ln -s "$target" "$link"
    exit 0
fi
echo 'Netcatty: /usr/bin/netcatty already exists with an unexpected target; refusing to overwrite it' >&2
exit 1
