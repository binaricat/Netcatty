// Each run creates a fresh local database. Never accept a URL, host, credential
// or container name from the project, test runner or user environment.
import { randomBytes } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { createConnection } from 'node:net';
import { setTimeout as sleep } from 'node:timers/promises';
import assert from 'node:assert/strict';
import {
  searchClients, searchClusters, clusterEnvironment, clusterCommands,
} from './search-clusters.mjs';
import { kylinFixture, prepareKylin, startKylin } from './kylin.mjs';
import { openTenBaseCommand } from './opentenbase.mjs';
import { cloudberryCommand } from './cloudberry.mjs';
import { polarDBX, preparePolarDBX } from './polardbx.mjs';
import { analyticsEngines, analyticsCommands, analyticsReady } from './analytics.mjs';

const engines = {
  'polardb-x': polarDBX,
  // HighGo's open-source edition, PG listener only. The commercial edition is separate.
  'highgo-community': [
    'ivorysql/ivorysql:5.0-ubi8@sha256:21efaf165584e678e35fc7a578d20560f96335b245ed1244b95b31b5b42309d6',
    5432,
    'probe',
    'probe',
  ],
  ...analyticsEngines,
  nacos: [
    'nacos/nacos-server:v2.4.3@sha256:00774155ca5816f81d8bdc9e3a73d2f41f40542c3bc47bbce7791d1cec9d3fae',
    8848,
    '',
    '',
    '/nacos/v1/console/health/readiness',
  ],
  manticoresearch: [
    'manticoresearch/manticore:7.0.0@sha256:bcc751151b7751ad832c89fcc666c4602506a31d7d09b942fc0781e15a6539fb',
    9306,
    '',
    '',
  ],
  doris: [
    'apache/doris:all-in-one-4.1.5@sha256:7c9c0348659d3229c667246926bb8cc72d0593cef9945126c5cf8fda92fcebab',
    9030,
    'root',
    'probe',
  ],
  cassandra: [
    'cassandra@sha256:8b774810a1a6cf1c5974c4a719b84b3f9096d5d12e923c56e3f8031a942e8bf9',
    9042,
    '',
    'probe',
  ],
  scylladb: [
    'scylladb/scylla@sha256:a9d904089abe9a4f8b5b893ebb5b5bf8b5a1bd0dc6658921cf05f89d3712289c',
    9042,
    '',
    'probe',
  ],
  pulsar: [
    'apachepulsar/pulsar@sha256:ff2beeb3ff9358778ecf340b9e82f08ecd0f34ad3cd596f265e9575a3d8ba57f',
    8080,
    '',
    '',
    '/admin/v2/brokers/health',
  ],
  ...searchClusters,
  turso: [
    'ghcr.io/tursodatabase/libsql-server@sha256:df2fc3d8753aa096b0df0d1f2a16d6009442992f62b2bc6292d96b8a3f5f6de9',
    8080, '', '', '/health',
  ],
  tdengine: [
    'tdengine/tdengine@sha256:8a4ab7a4843066939d94d5b2d73f7f56292fe463aee76359aaad3adb44090203',
    6041, 'root', 'probe',
  ],
  influxdb3: [
    'influxdb@sha256:99894fb21b9e988f24194a33801e375d94cd1c2fd9611ec248e76493eaed028f',
    8181, '', 'probe', '/health',
  ],
  trino: [
    'trinodb/trino@sha256:a591436ddc20cef15a4424704423326828591727b0e7c40c6ea4165d4564df67',
    8080,
    '',
    '',
    '/v1/info',
  ],
  influxdb: [
    'influxdb@sha256:299ebda2c7e308dbef42e26ac9b8fd1d9b3bcb8a0aee80c6509aa0219c1d0290',
    8086,
    '',
    '',
    '/ping',
  ],
  weaviate: [
    'semitechnologies/weaviate@sha256:b2d9ba55db2a8b92a10004ffa467d5684851bc375bbb624840b5369e40ff3dee',
    8080,
    '',
    '',
    '/v1/.well-known/ready',
  ],
  zookeeper: [
    'zookeeper@sha256:9980cafbff742c15b339811ae829faa61c69154606ec504223560da9d31acd43',
    2181,
    '',
    '',
  ],
  victoriametrics: [
    'victoriametrics/victoria-metrics@sha256:98363e91a586c6cf095833bbb284eddc303d606aa018d6757a74e35a4a4e9afb',
    8428,
    '',
    '',
    '/health',
  ],
  dolt: [
    'dolthub/dolt-sql-server@sha256:68c80de66f1a46cc6b9f9b0abf3f265f3c8d4579af52f82f52663b0a469265e6',
    3306,
    'root',
    'probe',
  ],
  starrocks: [
    'starrocks/allin1-ubuntu:3.4.3@sha256:fd5060028bca6e145b343a884b28640cbe5083fda3427169b003b5ee378e7e8d',
    9030, 'root', 'probe',
  ],
  greatsql: [
    'greatsql/greatsql:8.0.32-26@sha256:956a19a66eaa3d559d08a0a401e5021306a4ab46252277fb0358590ab5761654',
    3306, 'probe', 'probe',
  ],
  tidb: [
    'pingcap/tidb@sha256:490861bd4a2fa643dbe76b77ffecafcad66e6a42774e580b82f4ec2429a80e57',
    4000,
    'root',
    'test',
  ],
  questdb: [
    'questdb/questdb@sha256:bc644dc8e8c990986a6dd9393ed27c6d642aadec70c3bd480dc1ce730a5a6a76',
    8812,
    'admin',
    'qdb',
  ],
  kafka: [
    'apache/kafka-native@sha256:c20b97f0a3990771f52bf7855ccb9ae82ac683a357a101482ba349dfb2ae0cdb',
    9092,
    '',
    '',
  ],

  qdrant: [
    'qdrant/qdrant@sha256:bd67306b6cc77c98122cada2321eb60b20d00b19d26cb61c86681e7bd5951498',
    6333,
    '',
    '',
    '/readyz',
  ],
  rabbitmq: [
    'rabbitmq@sha256:f1991b7d1d191a1f98bcf1574917b7fd43758189383049fef398e79f0592a88c',
    15672,
    'probe',
    '',
    '/',
  ],
  // The 2.x release only shipped Linux x86-64. Use a pinned image with curl
  // and tar, then start the verified upstream executable as an unprivileged user.
  'etcd-2': [
    'eclipse-temurin:11-jre@sha256:018cce17ccb96115bcdaa2d6d463d776a9342801825f5e60fe55d8adbed3eb95',
    2379, '', '', '/health',
  ],
  etcd: [
    'gcr.io/etcd-development/etcd@sha256:9079538aa6e9ff9a57b4d737ca1f03f978e7b9e8fe45bb91b19bd933deb98912',
    2379,
    '',
    '',
    '/health',
  ],
  meilisearch: [
    'getmeili/meilisearch@sha256:bed3fb650e62da53145777204891159242f6ea4ce69e215b36223af4aa64a0ae',
    7700,
    '',
    '',
    '/health',
  ],
  consul: [
    'hashicorp/consul@sha256:9e69b807722ffe0308386b2df9c2943702c2d97eacfcb35c4ccc387042f5991c',
    8500,
    '',
    '',
    '/v1/status/leader',
  ],
  rqlite: [
    'rqlite/rqlite@sha256:a47f4f795fe11642928372bd7bc100927b169aff9e6d689a878d2a5ef04b1176',
    4001,
    '',
    'main',
    '/readyz',
  ],
  mqtt: [
    'eclipse-mosquitto@sha256:6a332cc7a8dbe011cbc076180cbb76b37c6f0f55809682ea08e7980ef0112ad9',
    1883,
    '',
    '',
  ],
  kwdb: [
    'kwdb/kwdb@sha256:125409331004a727a585f82a02315a39e54e52446fa6b00da04f1d9483cf90d0',
    26257,
    'root',
    'defaultdb',
  ],
  cockroachdb: [
    'cockroachdb/cockroach@sha256:e2a3ae4463640c38c21cea1c5c1baf1a96f38743063a5ab60dd051d286877a1c',
    26257,
    'root',
    'defaultdb',
  ],
  couchdb: [
    'couchdb@sha256:d9b6609989f1d47822e84005946cecc2fd49e4be5e4f35da960d4379f6c60de0',
    5984,
    'probe',
    '',
    '/_up',
  ],

  neo4j: [
    'neo4j:5.26-community@sha256:1d8d184679210c332c1ce719bc6b4d17dbed03ee80c419d0c10296fe6ecf3fd5',
    7687,
    'neo4j',
    'neo4j',
  ],
  kylin: kylinFixture,
  opentenbase: [
    'rockylinux:8@sha256:bb506c7fb739275cb4af329f8ff21c558af43b4398bf1bb3d93ae417dac92732',
    11000, 'opentenbase', 'postgres',
  ],
  opengauss: [
    'opengauss/opengauss-server@sha256:d554be1b8b08165a8b19348f0ca236b5d61a4832ffadac0340ded973c34f38e4',
    5432,
    'probe',
    'postgres',
  ],
  postgres: [
    'postgres:17-alpine@sha256:84962f84a57fd2e6333de040999ad81cb6497e10bbf428579955fec06c5db325',
    5432,
    'probe',
    'probe',
  ],
  cloudberry: [
    'ubuntu:24.04@sha256:b70dd3c4c01054b2d52f59986b17a9b070612a0a8eee1bc8a8dde885bd120e18',
    5432,
    'probe',
    'probe',
  ],
  oceanbase: [
    'oceanbase/oceanbase-ce:4.3.5.6-106000012026040916@sha256:31086a6900c21c479c2bcd942b6a28c53b17a51f4e9b9eb8eafcc596adfcd2e3',
    2881, // Direct observer port, not the optional 2883 proxy.
    'root@test',
    'probe',
  ],
  mysql: [
    'mysql:8.4@sha256:2eefa37102820b382a2655dd5f0d3c237dc9e7101881cf8606f0552b134676ac',
    3306,
    'probe',
    'probe',
  ],
  sqlserver: [
    'mcr.microsoft.com/mssql/server:2022-latest@sha256:aa8b3d8c1fcfbc2613c30c9f47df4cdb83cca7d1af3793809be23d9268dc8aff',
    1433,
    'sa',
    'probe',
  ],
  mariadb: [
    'mariadb:11@sha256:2b25eed044d8a905fc485627cd479a424b44561ae5f5a39b63cc3e89edbb20d8',
    3306,
    'probe',
    'probe',
  ],
  redis: [
    'redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe',
    6379,
    '',
    '',
  ],
  'mongodb-legacy-4': [
    'mongo:4.4.29@sha256:52c42cbab240b3c5b1748582cc13ef46d521ddacae002bbbda645cebed270ec0',
    27017,
    'root',
    'probe',
  ],
  mongodb: [
    'mongo:7@sha256:2e7d41a1f44c2298ee549ab9be485f1e09fc80864b39d55b2a738d7bd8651208',
    27017,
    'root',
    'probe',
  ],
  clickhouse: [
    'clickhouse/clickhouse-server:24-alpine@sha256:82499fdb60e5bfaefb1e8f06f00a8857d61643fd6081c3f476ab6c7ff6d78766',
    8123,
    'probe',
    'probe',
  ],
};
const variants = {
  mq: 'pulsar',
  'easysearch-opensearch': 'opensearch',
  'neo4j-http': 'neo4j',
  'opengauss-sql': 'opengauss',
  'kwdb-sql': 'kwdb',
  custom_postgres: 'postgres',
  custom_mysql: 'mysql',
  'mongodb-legacy': 'mongodb',
  'etcd-v2': 'etcd',
};
// Service version and driver choice are independent. For instance, both
// a real 2.x server and the 3.x compatibility API use the same V1 driver.
const clients = {
  'polardb-x': 'polardb',
  'highgo-community': 'highgo',
  ...searchClients,
  'etcd-2': 'etcd-v2',
  'mongodb-legacy-4': 'mongodb-legacy',
  'neo4j-http': 'neo4j',
  'opengauss-sql': 'opengauss',
  'kwdb-sql': 'kwdb',
};
export const available = ['sqlite', ...Object.keys(engines), ...Object.keys(variants)];
const host = '127.0.0.1';

function docker(args, vars = {}) {
  return execFileSync('docker', args, {
    encoding: 'utf8',
    env: { ...process.env, ...vars },
    timeout: 180000,
    stdio: ['ignore', 'pipe', 'pipe'],
  }).trim();
}

function transport(port, sockets) {
  return {
    async connect(endpoint) {
      assert.equal(endpoint.host, host);
      assert.equal(endpoint.port, port);
      assert(!endpoint.tls);
      const socket = createConnection({ host, port });
      sockets.add(socket);
      socket.on('close', () => sockets.delete(socket));
      socket.setTimeout(15000, () => socket.destroy(new Error('Fixture socket timed out')));
      await once(socket, 'connect');
      const input = socket[Symbol.asyncIterator]();
      return {
        async read() {
          const { done, value } = await input.next();
          return done ? null : new Uint8Array(value);
        },
        async write(bytes) {
          await new Promise((resolve, reject) => socket.write(bytes, (e) => (e ? reject(e) : resolve())));
        },
        async close() {
          if (socket.closed) return;
          const closed = once(socket, 'close');
          socket.destroy();
          await closed;
        },
      };
    },
  };
}

function fixturePassword(engine, username) {
  if (!username || ['cockroachdb', 'kwdb', 'tidb'].includes(engine)) return '';
  if (engine === 'doris' || engine === 'starrocks') return '';
  if (engine === 'kylin' || engine === 'opengauss' || engine === 'sqlserver') return 'aB9!' + randomBytes(14).toString('hex');
  // TDengine requires mixed case, a digit and punctuation.
  if (engine === 'tdengine') return 'aB9!' + randomBytes(9).toString('hex');
  return randomBytes(16).toString('hex');
}

// Alive can become true before the first storage report. The frontend
// rejects even a single replica until that backend has usable capacity.
function readyStarRocks(cli, id) {
  const client = ['exec', id, 'mysql', '-h127.0.0.1', '-P9030', '-uroot', '-B', '-e'];
  const [header, ...rows] = cli([...client, 'SHOW BACKENDS']).split('\n');
  const columns = header.split('\t');
  const backend = rows.map(row => row.split('\t')).find(fields =>
    fields[columns.indexOf('Alive')] === 'true' &&
    fields[columns.indexOf('SystemDecommissioned')] === 'false' &&
    Number.parseFloat(fields[columns.indexOf('AvailCapacity')]) > 0);
  if (!backend) return false;
  cli([...client, 'CREATE DATABASE IF NOT EXISTS probe']);
  // Even a positive capacity can precede tablet placement readiness.
  // Confirm the same storage policy as the test before handing off.
  cli([...client, 'CREATE TABLE IF NOT EXISTS probe.ready_probe (id INT NOT NULL) ' +
    'PRIMARY KEY(id) DISTRIBUTED BY HASH(id) BUCKETS 1 PROPERTIES ("replication_num"="1")']);
  cli([...client, 'DROP TABLE probe.ready_probe FORCE']);
  console.log('StarRocks backend', backend[columns.indexOf('Version')]);
  return true;
}

export async function isolated(lane, fn) {
  const engine = variants[lane] ?? lane;
  assert(available.includes(lane));
  if (engine === 'sqlite') return fn({ engine, sqliteSeedDemo: false });
  const [image, defaultPort, username, database, health] = engines[engine];
  const internal = lane === 'neo4j-http' ? 7474 : defaultPort;
  const protocol = lane === 'neo4j-http' ? 'http' : undefined;
  const password = fixturePassword(engine, username);
  if (engine === 'sqlserver') {
    assert(
      process.env.ACCEPT_EULA === 'Y' || process.env.NETCATTY_ACCEPT_MSSQL_EULA === 'Y',
      'SQL Server fixture requires explicit ACCEPT_EULA=Y (or NETCATTY_ACCEPT_MSSQL_EULA=Y)',
    );
  }
  const vars =
    {
      neo4j: {
        NEO4J_AUTH: 'neo4j/' + password,
        NEO4J_server_memory_heap_max__size: '512m',
        NEO4J_server_memory_heap_initial__size: '256m',
        NEO4J_server_memory_pagecache_size: '128m',
      },
      cassandra: { MAX_HEAP_SIZE: '512M', HEAP_NEWSIZE: '96M' },
      pulsar: { PULSAR_MEM: '-Xms256m -Xmx512m -XX:MaxDirectMemorySize=512m' },
      opentenbase: { PGPASSWORD: password },
      'highgo-community': { IVORYSQL_USER: username, IVORYSQL_PASSWORD: password, IVORYSQL_DB: database },
      'polardb-x': { mem_size: '1024', PROBE_PASSWORD: password },
      opengauss: { GS_USERNAME: username, GS_PASSWORD: password, GS_DB: database },
      postgres: { POSTGRES_USER: username, POSTGRES_PASSWORD: password, POSTGRES_DB: database },
      cloudberry: { CB_PROBE_PASSWORD: password },
      oceanbase: { MODE: 'SLIM', OB_TENANT_PASSWORD: password, OB_DATABASE: database },
      greatsql: {
        MYSQL_DATABASE: database,
        MYSQL_USER: username,
        MYSQL_PASSWORD: password,
        MYSQL_RANDOM_ROOT_PASSWORD: 'yes',
      },
      mysql: {
        MYSQL_DATABASE: database,
        MYSQL_USER: username,
        MYSQL_PASSWORD: password,
        MYSQL_RANDOM_ROOT_PASSWORD: 'yes',
      },
      sqlserver: {
        ACCEPT_EULA: 'Y',
        MSSQL_SA_PASSWORD: password,
        MSSQL_PID: 'Developer',
      },
      mariadb: {
        MARIADB_DATABASE: database,
        MARIADB_USER: username,
        MARIADB_PASSWORD: password,
        MARIADB_RANDOM_ROOT_PASSWORD: 'yes',
      },
      'mongodb-legacy-4': { MONGO_INITDB_ROOT_USERNAME: username, MONGO_INITDB_ROOT_PASSWORD: password },
      mongodb: { MONGO_INITDB_ROOT_USERNAME: username, MONGO_INITDB_ROOT_PASSWORD: password },
      redis: {},
      tdengine: {TAOS_TELEMETRY_REPORTING: '0'},
      influxdb: { INFLUXDB_REPORTING_DISABLED: 'true' },
      consul: { CONSUL_LOCAL_CONFIG: '{"disable_update_check":true}' },
      weaviate: {
        AUTHENTICATION_ANONYMOUS_ACCESS_ENABLED: 'true',
        PERSISTENCE_DATA_PATH: '/var/lib/weaviate',
        DEFAULT_VECTORIZER_MODULE: 'none',
        DISABLE_TELEMETRY: 'true',
      },
      dolt: { DOLT_ROOT_HOST: '%', DOLT_ROOT_PASSWORD: password, DOLT_DISABLE_METRICS: '1' },
      questdb: { QDB_PG_PASSWORD: password, QDB_TELEMETRY_ENABLED: 'false' },
      couchdb: { COUCHDB_USER: username, COUCHDB_PASSWORD: password },
      nacos: {
        MODE: 'standalone',
        JVM_XMS: '256m',
        JVM_XMX: '512m',
        JVM_XMN: '128m',
        JAVA_OPT_EXT: '-XX:ActiveProcessorCount=2',
      },
      databend: { QUERY_DEFAULT_USER: username, QUERY_DEFAULT_PASSWORD: password, QUERY_STORAGE_TYPE: 'fs' },
      iotdb: { JAVA_TOOL_OPTIONS: '-XX:ActiveProcessorCount=2' },
      manticoresearch: { searchd_threads: '2' },
      ...clusterEnvironment,
      qdrant: { QDRANT__TELEMETRY_DISABLED: 'true' },
      rabbitmq: { RABBITMQ_DEFAULT_USER: username, RABBITMQ_DEFAULT_PASS: password },
      meilisearch: { MEILI_NO_ANALYTICS: 'true' },
      cockroachdb: { COCKROACH_SKIP_ENABLING_DIAGNOSTIC_REPORTING: 'true' },
      clickhouse: { CLICKHOUSE_USER: username, CLICKHOUSE_PASSWORD: password, CLICKHOUSE_DB: database },
    }[engine] ?? {};
  const command =
    {
      ...clusterCommands,
      opentenbase: openTenBaseCommand,
      cloudberry: cloudberryCommand,
      ...analyticsCommands,
      postgres: process.env.NETCATTY_LIVE_MONITOR === '1'
        ? ['postgres', '-c', 'shared_preload_libraries=pg_stat_statements']
        : [],
      influxdb3: ['influxdb3', 'serve', '--node-id', 'test', '--object-store', 'memory', '--without-auth'],
      scylladb: ['--smp', '1', '--memory', '768M', '--overprovisioned', '1', '--developer-mode', '1'],
      pulsar: ['bin/pulsar', 'standalone', '--no-functions-worker', '--no-stream-storage'],
      dolt: [
        '-c',
        'mkdir -p /docker-entrypoint-initdb.d; echo "CREATE DATABASE probe;" > /docker-entrypoint-initdb.d/probe.sql; exec docker-entrypoint.sh',
      ],
      'etcd-2': [
        'sh', '-ec',
        `curl -q -fsS --max-time 30 --max-filesize 7284088 -o etcd.tgz https://storage.googleapis.com/etcd/v2.3.8/etcd-v2.3.8-linux-amd64.tar.gz
        echo '3431112f97105733aabb95816df99e44beabed2cc96201679e3b3b830ac35282  etcd.tgz' | sha256sum -c -
        tar -xzf etcd.tgz --strip-components=1 etcd-v2.3.8-linux-amd64/etcd
        exec ./etcd --data-dir=/tmp/etcd-data --listen-client-urls=http://0.0.0.0:2379 --advertise-client-urls=http://127.0.0.1:2379`,
      ],
      etcd: [
        '/usr/local/bin/etcd',
        '--listen-client-urls=http://0.0.0.0:2379',
        '--advertise-client-urls=http://127.0.0.1:2379',
        '--enable-v2=' + String(lane === 'etcd-v2'),
      ],
      consul: ['agent', '-dev', '-client=0.0.0.0', '-disable-host-node-id'],
      mqtt: [
        'sh',
        '-c',
        'printf "listener 1883\nallow_anonymous true\n" > /tmp/test.conf && exec mosquitto -c /tmp/test.conf',
      ],
      kwdb: [
        '/kaiwudb/bin/kwbase',
        'start-single-node',
        '--insecure',
        '--listen-addr=0.0.0.0:26257',
        '--http-addr=127.0.0.1:8080',
        '--store=/tmp/kwdb',
        '--cache=64MiB',
      ],
      cockroachdb: [
        'start-single-node',
        '--insecure',
        '--store=type=mem,size=768MiB',
        '--cache=64MiB',
        '--max-sql-memory=64MiB',
      ],
    }[engine] ?? [];
  if ((engine === 'starrocks' && process.env.NETCATTY_APPLE_STARROCKS === '1') ||
      (engine === 'opengauss' && process.env.NETCATTY_APPLE_GAUSS === '1') ||
      (['kwdb', 'cockroachdb', 'opengauss'].includes(engine) && process.env.NETCATTY_APPLE_PG === '1')) {
    const { localSql } = await import('./apple-sql.mjs');
    return localSql({ image, internal, command, vars, readyStarRocks },
      { engine, host, username, database, password }, transport, fn);
  }
  const socketPath = docker(['context', 'inspect', '--format', '{{.Endpoints.docker.Host}}']);
  assert(socketPath.startsWith('unix:///') && !process.env.DOCKER_HOST, 'Only local Docker contexts allowed');
  const sockets = new Set();
  const name = 'netcatty-baseline-' + randomBytes(12).toString('hex');
  const args = [
    'run',
    '--rm',
    '-d',
    '--name',
    name,
    '-p',
    host + '::' + internal,
    ...Object.keys(vars).flatMap((k) => ['-e', k]),
    ...(engine === 'etcd-2'
      ? ['--user=65534:65534', '--cap-drop=ALL', '--security-opt=no-new-privileges', '--memory=256m', '--cpus=1', '--workdir=/tmp']
      : []),
    ...(engine === 'mongodb-legacy-4' ? ['--memory=1g', '--cpus=2'] : []),
    ...(engine === 'kwdb' ? ['--memory=2g', '--cpus=2', '--workdir=/kaiwudb/bin'] : []),
    ...(engine === 'opentenbase'
      ? ['--platform=linux/amd64', '--user=65534:65534', '--cap-drop=ALL', '--security-opt=no-new-privileges',
        '--memory=2g', '--cpus=2', '--workdir=/tmp']
      : []),
    ...(engine === 'opengauss' ? ['--memory=2g', '--cpus=2', '--shm-size=256m'] : []),
    ...(engine === 'clickhouse' ? ['--pull=never', '--memory=2g', '--cpus=2'] : []),
    ...(engine === 'databend' ? ['--pull=never'] : []),
    ...(engine === 'highgo-community' ? ['--pull=never', '--memory=1g', '--cpus=2'] : []),
    ...(engine === 'polardb-x' ? ['--pull=never', '--memory=5g', '--cpus=3'] : []),
    ...(engine === 'doris' ? ['--memory=6g', '--cpus=3'] : []),
    ...(engine === 'cloudberry' ? ['--memory=3g', '--cpus=2', '--shm-size=256m'] : []),
    ...(engine === 'sqlserver' ? ['--platform=linux/amd64', '--pull=never', '--memory=3g', '--cpus=2'] : []),
    ...(engine === 'oceanbase' ? ['--memory=8g', '--cpus=3'] : []),
    ...(['scylladb', 'starrocks'].includes(engine) ? ['--memory=4g', '--cpus=2'] : []),
    ...(['trino', 'cassandra', 'pulsar', ...Object.keys(analyticsEngines)].includes(engine) ? ['--memory=2g', '--cpus=2'] : []),
    ...(['nacos', 'manticoresearch'].includes(engine) ? ['--memory=1g', '--cpus=2'] : []),
    ...(engine === 'dolt' ? ['--entrypoint', 'sh'] : []),
    image,
    ...command,
  ];
  const id = engine === 'kylin' ? startKylin(docker, name, args) : docker(args, vars);
  assert.match(id, /^[a-f0-9]{64}$/);
  const cleanup = () => {
    try {
      docker(['rm', '-f', '-v', id]);
    } catch (e) {
      // A container with --rm can already be removed after a startup error.
      if (docker(['ps', '-aq', '--filter', 'id=' + id])) throw e;
    }
    if (engine === 'kylin') docker(['network', 'rm', name]);
  };
  const interrupted = () => {
    try {
      cleanup();
    } finally {
      process.exit(130);
    }
  };
  process.once('SIGINT', interrupted);
  process.once('SIGTERM', interrupted);
  try {
    const address = docker(['port', id, internal + '/tcp']);
    assert.match(address, /^127\.0\.0\.1:\d+$/);
    const port = Number(address.split(':')[1]);
    const startupSeconds = ['polardb-x', 'opentenbase', 'hbase', 'prestosql', 'oceanbase', 'cloudberry', 'sqlserver'].includes(engine) ? 200 : 60;
    for (let i = 0; i < startupSeconds; i++) {
      if (docker(['inspect', '--format', '{{.State.Running}}', id]) !== 'true')
        throw new Error('Fixture stopped during startup');
      if (engine === 'polardb-x' && preparePolarDBX(docker, id)) break;
      if (engine === 'kylin') {
        await prepareKylin(docker, id, address, password);
        break;
      }
      if (engine === 'tdengine') {
        // Rotate the disposable container's bootstrap credential before
        // handing this endpoint to the workbench.
        try {
          const result = docker(['exec', id, 'taos', '-s', 'CREATE DATABASE IF NOT EXISTS probe']);
          if (/Create OK|Query OK/i.test(result)) {
            const changed = docker(['exec', id, 'taos', '-s', "ALTER USER root PASS '" + password + "'"]);
            if (!/Alter OK|Query OK/i.test(changed)) throw new Error('Credential rotation failed');
            break;
          }
        } catch (err) {
          if (err.message === 'Credential rotation failed' || i + 1 === startupSeconds)
            throw new Error('TDengine bootstrap failed');
        }
      }
      if (Object.hasOwn(analyticsEngines, engine)) {
        try {
          if (await analyticsReady(engine, address, username, password)) break;
        } catch {}
      }
      if (health) {
        try {
          const res = await fetch('http://' + address + health, {
            redirect: 'error',
            signal: AbortSignal.timeout(1500),
          });
          const body = await res.text();
          if (engine === 'dynamodb' && res.status === 400 && body.includes('#MissingAuthenticationToken')) break;
          if (res.ok && (engine !== 'trino' || JSON.parse(body).starting === false) && (engine !== 'consul' || body.includes(':'))) break;
        } catch {}
      }
      if (engine === 'doris' && docker(['inspect', '--format', '{{.State.Health.Status}}', id]) === 'healthy') {
        // Wait for this instance's FE and BE to be ready before creating the empty database.
        docker(['exec', id, 'mysql', '-h127.0.0.1', '-P9030', '-uroot', '-e', 'CREATE DATABASE probe']);
        break;
      }
      if (engine === 'starrocks') {
        try {
          if (readyStarRocks(docker, id)) break;
        } catch {
          // FE may accept connections before the single backend registers.
        }
      }
      if (engine === 'sqlserver') {
        try {
          const collation = process.env.NETCATTY_MSSQL_UNICODE === '1'
            ? 'SQL_Latin1_General_CP1_CI_AS'
            : 'Latin1_General_100_CI_AS_SC_UTF8';
          docker([
            'exec',
            id,
            'sh',
            '-c',
            'SQLCMDPASSWORD="$MSSQL_SA_PASSWORD" /opt/mssql-tools18/bin/sqlcmd -S 127.0.0.1,1433 -U sa -C -No -b -Q "IF DB_ID(N\'probe\') IS NULL CREATE DATABASE [probe] COLLATE ' + collation + '; SELECT 1"',
          ]);
          break;
        } catch {
          // SQL Server may still be recovering system databases.
        }
      }
      if (engine === 'cassandra' || engine === 'scylladb') {
        // The workbench selects a keyspace during connect. Provide only an
        // empty namespace in this run's new, unpublished container filesystem.
        try {
          docker(['exec', id, 'cqlsh', '-e',
            "CREATE KEYSPACE IF NOT EXISTS probe WITH replication = {'class':'SimpleStrategy', 'replication_factor':1}"]);
          break;
        } catch (e) {
          if (i + 1 === startupSeconds) throw e;
        }
      }
      const ready = {
        opentenbase: /OpenTenBase probe ready/,
        cloudberry: /Cloudberry probe ready/,
        oceanbase: /boot success!/i,
        dolt: /Server ready|Server started|starting server with Config/i,
        kafka: /Kafka Server started|Kafka Server.*started/i,
        questdb: /enjoy|listening on.*8812|server-main.*started/i,
        tidb: /server is running MySQL protocol|server is running mysql protocol|server has started/i,
      }[engine];
      if (ready) {
        const log = execFileSync('docker', ['logs', '--tail', '100', id], {
          encoding: 'utf8',
          stdio: ['ignore', 'pipe', 'pipe'],
        });
        if (ready.test(log)) {
          await sleep(500);
          break;
        }
      }
      const logs = ['neo4j', 'redis'].includes(engine) ? docker(['logs', '--tail', '35', id]) : '';
      // Docker logs can be split between stdout and stderr. Recheck using the
      // database's own health command where startup uses a temporary instance.
      if (engine === 'neo4j' && logs.includes('Started.')) break;
      if (engine === 'redis' && logs.includes('Ready to accept connections')) break;

      if (
        [
          'opengauss',
          'highgo-community',
          'postgres',
          'mysql',
          'mariadb',
          'greatsql',
          'clickhouse',
          'mongodb',
          'mongodb-legacy-4',
          'mqtt',
          'cockroachdb',
          'kwdb',
          'manticoresearch',
          'milvus',
          'zookeeper',
        ].includes(engine)
      ) {
        try {
          const pid1 = docker(['exec', id, 'cat', '/proc/1/comm']);
          if (engine === 'clickhouse' && !pid1.startsWith('clickhouse')) throw Error('Initializing');
          if (engine === 'opengauss' && pid1 !== 'gaussdb') throw Error('Initializing');
          if (['mongodb', 'mongodb-legacy-4'].includes(engine) && pid1 !== 'mongod') throw Error('Initializing');
          const checks = {
            manticoresearch: ['mysql', '-h', host, '-P9306', '-e', 'SHOW TABLES'],
            milvus: ['curl', '-fsS', '--max-time', '2', 'http://127.0.0.1:9091/healthz'],
            zookeeper: ['zkServer.sh', 'status'],
            kwdb: ['/kaiwudb/bin/kwbase', 'sql', '--insecure', '--host=127.0.0.1', '-e', 'SELECT 1'],
            cockroachdb: ['/cockroach/cockroach', 'sql', '--insecure', '-e', 'SELECT 1'],
            mqtt: ['mosquitto_pub', '-t', 'ready', '-m', 'ok'],
            'mongodb-legacy-4': ['mongo', '--quiet', '--eval', 'db.runCommand({ping:1})'],
            mongodb: ['mongosh', '--quiet', '--eval', 'db.runCommand({ping:1})'],
            opengauss: ['su', '-', 'omm', '-c', 'gsql -d postgres -p 5432 -c "SELECT 1"'],
            postgres: ['pg_isready', '-h', host],
            'highgo-community': ['pg_isready', '-h', host, '-p', '5432', '-U', username, '-d', database],
            mysql: ['mysqladmin', 'ping', '-h', host],
            greatsql: [
              'sh', '-c',
              'MYSQL_PWD="$MYSQL_PASSWORD" /usr/local/GreatSQL/bin/mysql -h127.0.0.1 -u"$MYSQL_USER" "$MYSQL_DATABASE" -e "SELECT 1"',
            ],
            mariadb: ['mariadb-admin', 'ping', '-h', host],
            clickhouse: ['wget', '-qO-', 'http://127.0.0.1:8123/ping'],
          };
          docker(['exec', id, ...checks[engine]]);
          break;
        } catch {}
      }
      if (i + 1 === startupSeconds) throw new Error('Fixture startup timed out');
      await sleep(1000);
    }
    if (engine === 'highgo-community') {
      const [version, mode, schema] = docker([
        'exec', id, 'sh', '-c',
        'PGPASSWORD="$IVORYSQL_PASSWORD" psql -h127.0.0.1 -p5432 -Uprobe -dprobe -XAt -v ON_ERROR_STOP=1 ' +
          '-c "SELECT version(); SHOW ivorysql.compatible_mode; SELECT current_database()"',
      ]).split('\n');
      assert.match(version, /\(IvorySQL 5\.0\)/);
      assert.equal(mode, 'pg');
      assert.equal(schema, database);
      console.error('HighGo community', mode, version);
    }
    if (engine === 'oceanbase') {
      // The image prints its ready marker even when tenant initialization fails.
      // Read back the mode and database using the random per-run credential.
      const [mode, schema, version] = docker([
        'exec', id, 'sh', '-c',
        'MYSQL_PWD="$OB_TENANT_PASSWORD" obclient -h127.0.0.1 -P2881 -uroot@test -N -B -Dprobe ' +
          '-e "SELECT @@ob_compatibility_mode, DATABASE(), @@version_comment"',
      ]).split('\t');
      assert.equal(mode, 'MYSQL', 'Expected an OceanBase MySQL tenant');
      assert.equal(schema, database);
      console.error('OceanBase tenant', mode, schema, version);
    }
    if (engine === 'influxdb3') {
      const seed = await fetch('http://' + address + '/api/v3/write_lp?db=probe', {
        method:'POST', body:'sample,region=north reading=37i', redirect:'error',signal: AbortSignal.timeout(5000),
      });
      assert.equal(seed.ok,true,'seed failed: ' + await seed.text());
    }
    await fn(
      {
        engine: clients[lane] ?? lane,
        host,
        port,
        username,
        password,
        database,
        protocol,
        tlsMode: 'disable',
        timeoutMs: 15000,
      },
      transport(port, sockets),
      () => assert.equal(sockets.size, 0, 'Transport retained sockets on close'),
    );
  } finally {
    for (const socket of sockets) socket.destroy();
    process.off('SIGINT', interrupted);
    process.off('SIGTERM', interrupted);
    cleanup();
  }
}
