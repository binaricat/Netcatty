#!/usr/bin/env bash
# Linux, local Docker, nsenter. Run from the repository root as a user with
# network namespace access. Pass the --no-run executable, not a cargo command.
set -euo pipefail
case ${1:-} in rdp|tls|nla) mode=$1 ;; *) echo 'usage: echo-lab.sh rdp|tls|nla TEST_BINARY' >&2; exit 2 ;; esac
[[ -x $2 ]]
"$2" --list | grep -Fx 'rdp_desktop_echo: test'
[[ $(docker context inspect --format '{{.Endpoints.docker.Host}}') == unix://* ]]
[[ ${DOCKER_HOST:-unix://} == unix://* ]]
lab=scripts/test-lab/rdp
image=netcatty-echo-$$
cleanup() {
    if [[ -n ${container:-} ]]; then docker rm -f "$container" >/dev/null; fi
    docker image rm "$image" >/dev/null
}
docker build -q -t "$image" -f - "$lab" <<'EOF'
FROM ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    xrdp xorgxrdp xserver-xorg-core python3-tk fonts-dejavu-core xauth openssl \
    freerdp2-shadow-x11 xvfb winpr-utils && rm -rf /var/lib/apt/lists/*
COPY boot.sh /
COPY echo.py /desktop.py
RUN sed -i -E 's/^autorun=.*/autorun=Xorg/;s/^crypt_level=.*/crypt_level=high/;s/^(rdpdr|rdpsnd|cliprdr|rail|xrdpvr|tcutils)=.*/\1=false/' /etc/xrdp/xrdp.ini \
    && printf '#!/bin/sh\nexec python3 /desktop.py\n' >/etc/xrdp/startwm.sh
EOF
trap cleanup EXIT
container=$(docker run -d --init --network none --tmpfs /run --memory 1g "$image" sleep infinity)
cert=/etc/xrdp/cert.pem
if [[ $mode == nla ]]; then
    cert=/root/.config/freerdp/shadow/shadow.crt
    docker exec -d -e DISPLAY=:10 "$container" sh -ec '
        umask 077
        openssl rand -hex 16 >/run/password
        winpr-hash -u lab -p "$(cat /run/password)" -f sam >/run/sam
        Xvfb :10 -screen 0 800x600x24 -nolisten tcp &
        sleep 1
        python3 /desktop.py &
        exec freerdp-shadow-cli /sec:nla /sam-file:/run/sam +auth /bind-address:127.0.0.1'
else
    docker exec "$container" sed -i "s/^security_layer=.*/security_layer=$mode/" /etc/xrdp/xrdp.ini
    docker exec -d "$container" sh /boot.sh
fi
pid=$(docker inspect -f '{{.State.Pid}}' "$container")
[[ $pid -gt 1 ]]
for attempt in {1..100}; do
    if nsenter -t "$pid" -n ss -Hlt 'sport = :3389' | grep -q LISTEN; then break; fi
    if [[ $attempt == 100 ]]; then echo 'RDP listener did not start' >&2; exit 1; fi
    sleep .1
done
password=$(docker exec "$container" cat /run/password)
fp=$(docker exec "$container" openssl x509 -in "$cert" -noout -fingerprint -sha256)
NETCATTY_RDP_TEST_MODE=$mode NETCATTY_RDP_TEST_PASSWORD=$password NETCATTY_RDP_TEST_SHA256=SHA256:${fp#*=} \
    timeout 120 nsenter -t "$pid" -n "$2" --ignored --exact rdp_desktop_echo --nocapture
if [[ $mode == rdp ]]; then
    count=$(docker exec "$container" grep -c 'Non-TLS connection established.*security level : high' /var/log/xrdp.log)
    [[ $count -ge 2 ]]
    echo "xrdp high security: $count connections"
fi
