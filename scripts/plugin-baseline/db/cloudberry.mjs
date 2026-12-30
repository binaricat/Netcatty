// The official Apache release provides native Ubuntu binaries. Use the
// bundled single-node demo without SSH, host mounts or a multi-node cluster.
export const cloudberryCommand = ['bash', '-ec', String.raw`
cd /tmp
export DEBIAN_FRONTEND=noninteractive
apt-get -qq update
apt-get -qq install --no-install-recommends -y curl ca-certificates
arch="$(dpkg --print-architecture)"
case "$arch" in
  arm64) sha=2753ecd23b3aab00f2e8453f0dfcca9eeb9500ea80d15d97ebed4cc1c29ae6ca ;;
  amd64) sha=0cd7d054977618ee18819098506ac8aaf7d83fff1c194a124db6184fb47f194f ;;
  *) exit 1 ;;
esac
url=https://github.com/apache/cloudberry/releases/download/2.2.0-incubating
curl --proto '=https' --proto-redir '=https' -fsSL --retry 2 --max-time 45 -o cb.tgz \
  "$url/apache-cloudberry-db-incubating_2.2.0-1-ubuntu24.04_$arch.tar.gz"
echo "$sha  cb.tgz" | sha256sum -c -
tar -xzf cb.tgz
apt-get -qq install -y --no-install-recommends ./*.deb
useradd -m -s /bin/bash gpadmin
runuser -u gpadmin -- bash <<'PREP'
set -e
cd /home/gpadmin
source /usr/cloudberry-db/cloudberry-env.sh
export PORT_BASE=5432 NUM_PRIMARY_MIRROR_PAIRS=0 WITH_MIRRORS=false WITH_STANDBY=false
gpdemo >gpdemo.log 2>&1
export PGPORT=5432 PGDATABASE=postgres
[[ "$CB_PROBE_PASSWORD" =~ ^[[:xdigit:]]{32}$ ]]
psql -X -v ON_ERROR_STOP=1 <<SQL
CREATE ROLE probe LOGIN PASSWORD '$CB_PROBE_PASSWORD';
CREATE DATABASE probe OWNER probe;
SQL
echo 'host probe probe 0.0.0.0/0 scram-sha-256' >>"$(psql -XAtc 'show hba_file')"
psql -X -v ON_ERROR_STOP=1 -c 'SELECT pg_reload_conf()'
sleep 1
PGPASSWORD="$CB_PROBE_PASSWORD" psql -X -h 127.0.0.1 -U probe -d probe -Atc 'SELECT version()' | grep -F 'Apache Cloudberry 2.2.0-incubating'
PREP
echo 'Cloudberry probe ready'
exec sleep infinity
`];
