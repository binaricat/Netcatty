#!/bin/sh
# Electron's legacy postrm/postun uses update-alternatives --remove and can
# delete the package's new direct symlink after the native payload is unpacked.
# Its DebUpdater also calls app.relaunch() with the old /opt executable path.
# Restore only missing package entries; never overwrite another file or link.
set -eu
if [ ! -x /usr/lib/netcatty/netcatty ] || [ ! -x /usr/lib/netcatty/netcatty-legacy-relauncher ]; then
    echo 'Netcatty: installed native executable is missing' >&2
    exit 1
fi

ensure_link() {
    link=$1
    target=$2
    if [ -L "$link" ]; then
        if [ "$(readlink "$link")" = "$target" ]; then
            return 0
        fi
    elif [ ! -e "$link" ]; then
        # No force flag: a concurrent creator must not be overwritten either.
        ln -s "$target" "$link"
        return 0
    fi
    echo "Netcatty: $link already exists with an unexpected target; refusing to overwrite it" >&2
    return 1
}

trusted_dir() {
    directory=$1
    [ -d "$directory" ] && [ ! -L "$directory" ] &&
        [ "$(stat -c '%u' "$directory")" = 0 ] &&
        [ "$((0$(stat -c '%a' "$directory") & 022))" -eq 0 ]
}

if ! trusted_dir /usr/bin; then
    echo 'Netcatty: unsafe /usr/bin directory; cannot restore the launch entry' >&2
    exit 1
fi
# Before the release filename was normalized, our preview hook created this
# exact root-owned link. Upgrade it without following the old dangling target.
if [ -L /usr/bin/netcatty ] &&
   [ "$(stat -c '%u' /usr/bin/netcatty)" = 0 ] &&
   [ "$(readlink /usr/bin/netcatty)" = ../lib/netcatty/netcatty-gpui ]; then
    rm -- /usr/bin/netcatty
fi
ensure_link /usr/bin/netcatty ../lib/netcatty/netcatty
# Do not follow or create entries under a user-controlled legacy directory.
# Re-create only the removed Electron executable's name, not its libraries,
# data or user profile. Keep the empty directory on removal rather than trying
# to infer whether it previously belonged to another installer.
legacy=/opt/Netcatty
# dpkg can remove the now-empty /opt directory with the old package.
if [ ! -e /opt ] && [ ! -L /opt ]; then
    mkdir -m 0755 -- /opt
fi
if ! trusted_dir /opt; then
    echo 'Netcatty: unsafe /opt directory; cannot restore the legacy restart entry' >&2
    exit 1
fi
if [ ! -e "$legacy" ] && [ ! -L "$legacy" ]; then
    mkdir -m 0755 -- "$legacy"
fi
if ! trusted_dir "$legacy"; then
    echo 'Netcatty: unsafe /opt/Netcatty directory; cannot restore the legacy restart entry' >&2
    exit 1
fi
# A previous native preview used the same owned entry but pointed it directly
# at GPUI. Only replace that exact known root-owned symlink, not other targets.
if [ -L "$legacy/netcatty" ] &&
   [ "$(stat -c '%u' "$legacy/netcatty")" = 0 ] &&
   [ "$(readlink "$legacy/netcatty")" = /usr/lib/netcatty/netcatty-gpui ]; then
    rm -- "$legacy/netcatty"
fi
ensure_link "$legacy/netcatty" /usr/lib/netcatty/netcatty-legacy-relauncher
