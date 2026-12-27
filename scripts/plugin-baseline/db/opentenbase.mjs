// OpenTenBase v5.0 ships an x86-64 RPM. Run one centralized data node only.
// Keep the RPM, executable files, password and database in this disposable
// container. No rpm install hooks, SSH, privileged mode or host mount.
export const openTenBaseCommand = [
  'bash', '-ec',
  `set -o pipefail
  umask 077
  curl -q -fsSL --proto '=https' --max-time 120 --max-filesize 154100000 \\
    -o server.rpm https://github.com/OpenTenBase/OpenTenBase/releases/download/v5.0/opentenbase-5.0-i.x86_64.rpm
  echo 'feb9544b7c4efb721dc753f3032614d08d986ed85bcfed42a79a2bf2cce6be26  server.rpm' | sha256sum -c -
  # Rocky's Kerberos libraries need its system OpenSSL. Use the matching
  # server libpq from the RPM, which also ships another client version.
  rpm2archive -n - <server.rpm | tar --strip-components=5 -xf - \\
    --exclude='libcrypto.so*' --exclude='libssl.so*' --exclude='*.a' \\
    ./usr/local/install/opentenbase/{bin,share,lib}
  rm server.rpm
  ln -s /tmp/lib/libpq.so.5.10 /tmp/libpq.so.5
  export HOME=/tmp LD_LIBRARY_PATH=/tmp:/tmp/lib PATH=/tmp/bin:$PATH
  echo "$PGPASSWORD" >pw
  initdb --auth-local=trust --auth-host=md5 --pwfile=pw -D /tmp/data -E utf8 --locale=C \\
    --nodename dn001 --nodetype datanode -U opentenbase --master_gtm_nodename gtm0001 \\
    --master_gtm_ip 127.0.0.1 --master_gtm_port 20001 >/tmp/init.log 2>&1
  rm pw
  cat >>data/postgresql.conf <<'CONF'
is_centralized_mode = on
allow_dml_on_datanode = on
shared_buffers = 64MB
max_connections = 40
max_wal_senders = 5
max_replication_slots = 5
pg_workfile_max_entries = 500
port = 11000
listen_addresses = '*'
CONF
  echo 'host postgres opentenbase 0.0.0.0/0 md5' >>data/pg_hba.conf
  postgres --datanode -D /tmp/data >/tmp/server.log 2>&1 &
  pid=$!
  trap 'kill -INT "$pid"' TERM INT
  export PGUSER=opentenbase PGDATABASE=postgres PGPORT=11000 PGHOST=127.0.0.1
  for i in {1..30}; do
    if psql -c 'SELECT 1' >/dev/null 2>&1; then break; fi
    kill -0 "$pid"
    sleep 1
  done
  psql -v ON_ERROR_STOP=1 -c 'CREATE DEFAULT NODE GROUP default_group WITH (dn001)' \\
    -c 'CREATE SHARDING GROUP TO GROUP default_group' -c 'CLEAN SHARDING'
  echo 'OpenTenBase probe ready'
  wait "$pid"`,
];
