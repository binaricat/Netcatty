#!/bin/sh
# PID 1 in the disposable Debian guest only, invoked by systemd-fixture.mjs.
set -eu
test "$$" = 1 && test -f /etc/debian_version || exit 1
export DEBIAN_FRONTEND=noninteractive
apt-get -o Acquire::Retries=1 -o Acquire::http::Timeout=15 update
apt-get -y --no-install-recommends install systemd procps rsyslog bsdutils
cat >/etc/nc-syslog.conf <<'CONF'
module(load="imuxsock" SysSock.Use="off")
input(type="imuxsock" Socket="/run/nc-syslog")
*.* /var/log/syslog
CONF
cat >/etc/systemd/system/nc-syslog.service <<'UNIT'
[Unit]
Description=Isolated log socket
DefaultDependencies=no
[Service]
ExecStart=/usr/sbin/rsyslogd -n -f /etc/nc-syslog.conf -i /run/nc-syslog.pid
StandardOutput=null
StandardError=null
UNIT
cat >/usr/local/bin/cache <<'SH'
#!/bin/sh
trap 'echo $$ >>/run/reloaded' HUP
trap 'echo "<3>nc-fresh-追加"' USR1
if [ ! -f /run/ready ]; then
  i=0
  while [ "$i" -lt 60 ]; do
    echo "<6>nc-history-$i"
    i=$((i+1))
  done
fi
echo "<6>nc-info-启动"
echo "<4>nc-warn-警告"
echo "<3>nc-err-错误"
echo $$ >/run/ready
while :; do sleep 0.1; done
SH
chmod +x /usr/local/bin/cache
cat >/etc/systemd/system/cache.service <<'UNIT'
[Unit]
Description=Cache
Requires=systemd-journald.service
After=systemd-journald.service
DefaultDependencies=no
[Service]
ExecStart=/usr/local/bin/cache
ExecReload=/bin/kill -HUP $MAINPID
StandardOutput=journal
StandardError=null
UNIT
cat >/etc/systemd/system/worker.service <<'UNIT'
[Unit]
Description=Worker
DefaultDependencies=no
[Service]
ExecStart=/bin/sleep infinity
StandardOutput=null
StandardError=null
UNIT
cp /etc/systemd/system/worker.service /etc/systemd/system/updated.service
# Keep the stopped service loaded so that list-units --all can display it.
cat >/etc/systemd/system/monitor-fixture.target <<'UNIT'
[Unit]
Description=Monitor lifecycle
DefaultDependencies=no
Wants=cache.service
UNIT
export container=apple

exec /lib/systemd/systemd --unit=monitor-fixture.target --log-target=console --show-status=no
