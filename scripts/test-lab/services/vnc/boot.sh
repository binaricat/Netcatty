#!/bin/sh
# TigerVNC server on :0 with a synthetic desktop: a marker window on screen so
# pixel and input checks have a known target. Password comes from LAB_VNC_PASSWORD.
set -eu
: "${LAB_VNC_PASSWORD:?}"
mkdir -p /root/.vnc
umask 077
python3 - <<'PY' > /root/.vnc/passwd
import os
import sys
key = os.urandom(8)
word = (os.environ['LAB_VNC_PASSWORD'][:8].encode()).ljust(8, b'\0')[:8]
sys.stdout.buffer.write(key + bytes(a ^ key[i % 8] for i, a in enumerate(word)))
PY
chmod 600 /root/.vnc/passwd
cat > /root/.vnc/xstartup <<'EOF'
#!/bin/sh
xsetroot -solid '#1d3557' || true
xterm -fa Monospace -fs 14 -geometry 70x20+40+40 -T 'NETCATTY VNC LAB' -e sh -c 'echo NETCATTY VNC LAB; echo "host $(hostname)"; exec sh' &
exec sleep infinity
EOF
chmod 755 /root/.vnc/xstartup
exec Xvnc :0 -localhost no -rfbport 5900 -geometry 1280x800 -depth 24 -SecurityTypes VncAuth -PasswordFile /root/.vnc/passwd -AlwaysShared
