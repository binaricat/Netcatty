#!/bin/bash
set -eu
ulimit -c 0
exec unshare --mount --propagation private --net --ipc --pid --fork --mount-proc bash -eu -c '
    ip link set lo up
    mount -t tmpfs -o mode=1777 tmpfs /tmp
    mkdir /tmp/lab
    cp "$1" /tmp/lab/app.deb
    case $(sha256sum /tmp/lab/app.deb | cut -d" " -f1) in
        8aae00c109bb6c4dee1fd10d791aec4cd17ecea7022456187dab5f498bd4c2b4) echo v1.2.4 ;;
        8132424e616fda316336c84547497c6003d97ed55f62c6932bbd683c927b019e) echo v1.2.3 ;;
        *) echo "Unknown release digest" >&2; exit 1 ;;
    esac
    dpkg-deb -x /tmp/lab/app.deb /tmp/lab
    chmod 4755 /tmp/lab/opt/Netcatty/chrome-sandbox
    cp "$(command -v node)" /tmp/lab/node
    cp "$2" /tmp/lab/gpui
    limit=240
    if [[ ${6:-} == slot || ${6:-} == slot-other* ]]; then limit=420; fi
    if [[ ${3:-baseline} == candidate* ]]; then cp "${4:?native reader required}" /tmp/lab/read-native; fi
    if [[ ${3:-} == candidate-swap || ${3:-} == candidate-revoke ]]; then
        if [[ -n ${5:-} ]]; then cp "$5" /tmp/lab/read-prefs; fi
        if [[ ${6:-} == provider ]]; then test -x /tmp/lab/read-prefs; touch /tmp/lab/provider-mode; fi
        if [[ ${6:-} == slot || ${6:-} == slot-before || ${6:-} == slot-other || ${6:-} == slot-other-before ]]; then
            test -x /tmp/lab/read-prefs
            touch /tmp/lab/provider-mode /tmp/lab/slot /tmp/lab/"$6"
        fi
        if [[ ${6:-} == interrupt ]]; then cp "${7:?test application required}" /tmp/lab/exit-app; fi
    fi
    cp "$0"/*.mjs "$0"/edit.py "$0"/../native_x11.py /tmp/lab/
    if [[ ${3:-} == kde ]]; then
        cp -r "$4/usr" /tmp/lab/kde
        cp "${5:?native reader required}" /tmp/lab/read-native
    fi
    for d in /home /root /run /dev/shm; do mount -t tmpfs tmpfs "$d"; done
    chmod 1777 /dev/shm
    install -d -m700 -o nobody /home/lab /run/lab
    cd /home/lab
    setpriv --reuid=nobody --regid=nogroup --clear-groups env -i \
        PATH=/tmp/lab:/usr/bin:/bin HOME=/home/lab LANG=C.UTF-8 XDG_RUNTIME_DIR=/run/lab \
        XDG_DATA_HOME=/home/lab/data XDG_CONFIG_HOME=/home/lab/config \
        XDG_CACHE_HOME=/home/lab/cache XDG_CURRENT_DESKTOP=GNOME \
        timeout "$limit" xvfb-run -a dbus-run-session -- node /tmp/lab/check.mjs "${3:-baseline}"
    echo finished
' "$(dirname "$0")" "$@"
