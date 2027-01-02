#!/usr/bin/env bash
# Requires Linux user namespaces, /dev/net/tun, iproute2, OpenVPN 2.6+, OpenSSL and Python 3.
# Only the disposable server uses a TUN device. The client runs inside Netcatty.
set -euo pipefail
cd "$(dirname "$0")/.."
binary=$(cargo test --locked -p netcatty-transport --lib --no-run --message-format=json |
    python3 -c 'import json,sys
for line in sys.stdin:
    obj=json.loads(line)
    if obj.get("executable") and obj["target"]["name"] == "netcatty_transport":
        print(obj["executable"])')
test -x "$binary"
for mode in udp tcp; do
echo "Testing OpenVPN over $mode"
unshare --user --map-root-user --net bash -seu -- "$binary" "$mode" <<'NAMESPACE'
umask 077
dir=$(mktemp -d)
cd "$dir"
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$dir"' EXIT
ip link set lo up
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=TestCA -keyout ca.key -out ca.crt 2>/dev/null
for role in server client; do
    openssl req -new -newkey rsa:2048 -nodes -subj "/CN=$role" -keyout "$role.key" -out "$role.csr" 2>/dev/null
    printf 'keyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=%sAuth\n' "$role" > ext
    openssl x509 -req -in "$role.csr" -CA ca.crt -CAkey ca.key -CAcreateserial -days 1 -extfile ext -out "$role.crt"
done
openvpn --genkey secret tls.key
if [[ "$2" == tcp ]]; then
    server=tcp4-server
    client=tcp-client
    control=tls-auth
    key_args=(--tls-auth tls.key 0)
else
    server=udp4
    client=udp
    control=tls-crypt
    key_args=(--tls-crypt tls.key)
fi
openvpn --local 127.0.0.1 --proto "$server" --port 1194 --dev tun --disable-dco \
    --ca ca.crt --cert server.crt --key server.key --dh none "${key_args[@]}" \
    --server 10.83.0.0 255.255.255.0 --topology subnet --push 'dhcp-option DNS 10.83.0.1' >server.log 2>&1 &
for attempt in {1..100}; do
    grep -q 'Initialization Sequence Completed' server.log && break
    sleep .05
done
grep -q 'Initialization Sequence Completed' server.log || { cat server.log; exit 1; }
python3 - <<'PY' &
import asyncio, socket
async def echo(reader, writer):
    if writer.get_extra_info("peername")[0] == "10.83.0.1":
        writer.close()
        return
    while data := await reader.read(16384):
        writer.write(data)
        await writer.drain()
    writer.close()
class DNS(asyncio.DatagramProtocol):
    def connection_made(self, transport):
        self.transport = transport
    def datagram_received(self, data, addr):
        if addr[0] != '10.83.0.1' and data[12:] == b'\x04echo\x03vpn\x04test\0\0\1\0\1':
            self.transport.sendto(data[:2] + bytes.fromhex('8180 0001 0001 0000 0000') +
                data[12:] + bytes.fromhex('c00c 0001 0001 0000003c 0004') + socket.inet_aton('10.83.0.1'), addr)
async def main():
    await asyncio.get_running_loop().create_datagram_endpoint(DNS,local_addr=('10.83.0.1',53))
    server = await asyncio.start_server(echo,'10.83.0.1',20222)
    open('ready','w').close()
    await server.serve_forever()
asyncio.run(main())
PY
for attempt in {1..100}; do
    test -f ready && break
    sleep .05
done
test -f ready
export NETCATTY_TEST_OVPN="$dir/client.ovpn"
{
    printf 'client\ndev tun\nproto %s\nremote 127.0.0.1 1194\nremote-cert-tls server\nnobind\n' "$client"
    if [[ "$control" == tls-auth ]]; then echo 'key-direction 1'; fi
    for pair in ca:ca.crt cert:client.crt key:client.key "$control:tls.key"; do
        echo "<${pair%:*}>"
        cat "${pair#*:}"
        echo "</${pair%:*}>"
    done
} > "$NETCATTY_TEST_OVPN"
"$1" --ignored openvpn_live_echo --nocapture || { cat server.log; exit 1; }
NAMESPACE
done
