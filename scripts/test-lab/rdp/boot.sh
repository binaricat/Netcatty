set -eu
useradd -m lab
umask 077
openssl rand -hex 16 > /run/password
printf 'lab:%s\n' "$(cat /run/password)" | chpasswd
rm -f /etc/xrdp/key.pem /etc/xrdp/cert.pem
openssl req -x509 -nodes -newkey rsa:2048 -days 1 -subj /CN=localhost \
    -keyout /etc/xrdp/key.pem -out /etc/xrdp/cert.pem 2>/dev/null
umask 022
sh /usr/share/xrdp/socksetup
xrdp-sesman
exec xrdp --nodaemon
