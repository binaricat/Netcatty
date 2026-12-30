// A disposable local container and a fresh GPUI profile for every lane.
// Send the generated password only on stdin. Do not pass a connection URL.
import { spawnSync } from 'node:child_process';
import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';
import { isolated } from './fixtures.mjs';
import { preparePoints, checkPoints } from './influx-points.mjs';
import { searchClients } from './search-clusters.mjs';
import { prepareSearch } from './native-search.mjs';

const binary = process.env.NETCATTY_TEST_BINARY;
assert(
  binary && process.env.NETCATTY_SOURCE_PACKAGES,
  'Set NETCATTY_TEST_BINARY and NETCATTY_SOURCE_PACKAGES',
);
const inspectLeaks = process.env.NETCATTY_NATIVE_LEAKS === '1';
if (inspectLeaks) assert.equal(process.platform, 'darwin', 'Native leaks checks require macOS');
const lanes = process.argv.slice(2);
assert(
  lanes.length > 0 &&
    lanes.every((lane) =>
      [
        'neo4j',
        'neo4j-http',
        'cassandra',
        'scylladb',
        'doris',
        'pulsar',
        'pulsar-read',
        'mq-read',
        'mq',
        'postgres',
        'cloudberry',
        'opentenbase',
        'highgo-community',
        'kylin',
        'opengauss',
        'opengauss-sql',
        'mysql',
        'sqlserver',
        'polardb-x',
        'oceanbase',
        'mariadb',
        'cockroachdb',
        'kwdb',
        'kwdb-sql',
        'tidb',
        'greatsql',
        'starrocks',
        'starrocks-sql',
        'dolt',
        'custom_postgres',
        'custom_mysql',
        'clickhouse',
        'questdb',
        ...Object.keys(searchClients),
        'nacos',
        'manticoresearch',
        'meilisearch',
        'weaviate',
        'couchdb',
        'qdrant',
        'trino',
        'prestosql',
        'iotdb',
        'databend',
        'turso',
        'tdengine',
        'influxdb3',
        'rqlite',
        'influxdb',
        'victoriametrics',
        'etcd',
        'etcd-v2',
        'etcd-2',
        'zookeeper',
        'consul',
        'kafka',
        'mqtt',
        'rabbitmq',
        'redis',
        'mongodb',
        'mongodb-legacy',
        'mongodb-legacy-4',
      ].includes(lane),
    ),
);
// The V1 Kafka workbench only lists existing topics. Ask the disposable
// broker for metadata for one named topic to trigger auto-creation. No
// records are sent here. Only the original workbench publishes and fetches.
async function prepareKafka(config, transport) {
  const topic = Buffer.from('gpui_sample');
  const request = Buffer.alloc(20 + topic.length);
  request.writeInt32BE(request.length - 4);
  request.writeInt16BE(3, 4); // Metadata
  request.writeInt16BE(1, 6); // v1, empty client id
  request.writeInt32BE(1, 14); // one topic
  request.writeInt16BE(topic.length, 18);
  topic.copy(request, 20);

  const stream = await transport.connect(config);
  try {
    for (let i = 1; i <= 100; i++) {
      request.writeInt32BE(i, 8);
      await stream.write(request);
      let reply = Buffer.alloc(0);
      while (reply.length < 4 || reply.length < 4 + reply.readUInt32BE()) {
        const bytes = await stream.read();
        assert(bytes && reply.length + bytes.length <= 65536, 'Invalid Kafka fixture metadata');
        reply = Buffer.concat([reply, bytes]);
      }
      assert.equal(reply.readInt32BE(4), i);
      // Single-topic Metadata v1 result: error, name, internal flag, partitions.
      const offset = reply.indexOf(topic, 8);
      assert(offset >= 12);
      if (reply.readInt16BE(offset - 4) === 0 && reply.readInt32BE(offset + topic.length + 1) > 0)
        return;
      await sleep(100);
    }
    throw new Error('Kafka fixture topic unavailable');
  } finally {
    await stream.close();
  }
}

// Exercise reading even when the original publisher fails. The two -read lanes
// are separate from pulsar/mq, whose end-to-end publish checks must still fail
// if the broker rejects the original plugin's payload.
async function seedPulsar(port) {
  const base = 'http://127.0.0.1:' + port;
  const topic = '/persistent/public/default/gpui_sample';
  const options = { redirect: 'error', signal: AbortSignal.timeout(10000) };
  const created = await fetch(base + '/admin/v2' + topic, { ...options, method: 'PUT' });
  assert(created.ok, 'Pulsar fixture topic creation');
  await created.text();
  const payload = JSON.stringify({ event: '已发送', id: Date.now() });
  const published = await fetch(base + '/topics' + topic, {
    ...options,
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ messages: [{ payload }] }),
  });
  assert.equal(published.status, 200);
  assert.equal((await published.json()).messagePublishResults[0].errorCode, 0);
  return payload;
}

for (const lane of lanes) {
  const read = lane === 'pulsar-read' || lane === 'mq-read';
  const fixture = read ? lane.slice(0, -5) : lane === 'starrocks-sql' ? 'starrocks' : lane;
  await isolated(fixture, async (config, transport, assertReleased) => {
    assert.equal(config.host, '127.0.0.1');
    if (searchClients[lane] || ['couchdb', 'meilisearch', 'weaviate', 'qdrant'].includes(lane)) {
      await prepareSearch(config);
    }
    if (['opengauss-sql', 'kwdb-sql', 'starrocks-sql'].includes(lane)) config.sqlOnly = true;
    if (process.env.NETCATTY_LIVE_CANCEL === '1') {
      assert(['postgres', 'mysql', 'mariadb'].includes(lane), 'Unsupported SQL cancellation fixture');
      config.cancelProbe = true;
    }
    if (lane === 'influxdb') await preparePoints(config);
    if (read) config.pulsarProbe = await seedPulsar(config.port);
    if (lane === 'kafka') {
      await prepareKafka(config, transport);
      assertReleased();
    }
    const run = spawnSync(
      inspectLeaks ? '/usr/bin/leaks' : binary,
      [
        ...(inspectLeaks ? ['--atExit', '--', binary] : []),
        '--ignored',
        '--exact',
        '--nocapture',
        '--test-threads=1',
        'shell::plugin_settings_tests::source_live::original_workbench',
      ],
      {
        input: JSON.stringify(config),
        encoding: 'utf8',
        timeout: 150000,
        maxBuffer: 4 * 1024 * 1024,
      },
    );
    if (run.error) throw run.error;
    const full = run.stdout + run.stderr;
    const log = config.password ? full.replaceAll(config.password, '[redacted]') : full;
    if (lane === 'kafka' && process.env.NETCATTY_KAFKA_READBACK === '1') {
      // A failed publish acknowledgement is not proof the record was not written.
      // Observe in a new connection before the fixture is removed, even on failure.
      const { readback } = await import('./kafka-parity.mjs');
      const records = await readback(config, transport);
      assertReleased();
      console.log('kafka independent readback', JSON.stringify(records));
      if (run.status === 0) assert.deepEqual(records, ['{"event":"已发送","id":17}']);
    }
    if (run.status !== 0 || !log.includes('test result: ok. 1 passed; 0 failed;')) {
      process.stderr.write(log);
      throw new Error(lane + ' workbench test failed');
    }
    if (lane === 'clickhouse' || lane === 'databend') {
      const commits = Array.from(
        log.matchAll(/^independent table read: (.+)$/gm),
        ([, rows]) => JSON.parse(rows),
      );
      const clickhouse = lane === 'clickhouse';
      const expected = clickhouse
        ? [[[1, 'before']], [[1, '已编辑']], []]
        : [[['2', 'grid-before']], [['2', '来自表格']], []];
      assert.deepEqual(commits, expected, 'Missing independent readback for ' + lane);
      console.log(lane, clickhouse ? 'SQL writes, read-only table' : 'grid edits', JSON.stringify(commits));
    }
    if (lane === 'influxdb') {
      const evidence = 'influx-points: 37 before, 53 edited, removed, neighboring point retained';
      assert(log.includes(evidence), 'Missing InfluxDB point verification');
      await checkPoints(config);
      console.log(lane, evidence, 'and independently read back');
    }
    if (config.cancelProbe) {
      const result = log.match(/^cancel-query: (\w+) server acknowledged in (\d+) ms, same session and stream count verified$/m);
      assert.equal(result?.[1], lane, 'Missing SQL cancellation verification for ' + lane);
      console.log(result[0]);
    }
    if (lane === 'redis') {
      const kinds = ['hash', 'list', 'set', 'zset', 'stream'];
      const rows = [...log.matchAll(/^redis row (\w+): .*independent readback verified$/gm)];
      assert.deepEqual(rows.map((match) => match[1]), kinds);
      for (const [line] of rows) console.log(line);
      const collections = [...log.matchAll(/^redis collection (\w+): .*readback and delete verified$/gm)];
      assert.deepEqual(collections.map((match) => match[1]), kinds);
      for (const [line] of collections) console.log(line);
      const evidence = 'redis-monitor: server listeners 0-1-0-1-0-1, readbacks and stopped intervals verified';
      assert(log.includes(evidence), 'Missing Redis monitor verification');
      console.log(lane, evidence);
    }
    if (lane.startsWith('mongodb')) {
      const evidence = 'schema: 50/50 and 100 percent, refresh and cleanup verified';
      assert(log.includes(evidence), 'Missing type distribution verification for ' + lane);
      console.log(lane, evidence);
    }
    if (lane === 'mysql' || lane === 'mariadb') {
      const evidence = 'multi-db: both result sets, export menu and original database verified';
      assert(log.includes(evidence), 'Missing multi-database verification for ' + lane);
      console.log(lane, evidence);
    }
    if (process.env.NETCATTY_LIVE_MONITOR === '1') {
      for (const line of log.split('\n')) {
        if (/^(server samples: |status queries after close: )/.test(line)) console.log(line);
      }
    }
    if (inspectLeaks) {
      const summary = log.match(/^Process [0-9]+: 0 leaks for 0 total leaked bytes\.$/m);
      assert(summary, 'Missing clean leaks report for ' + lane);
      if (log.includes('security restrictions')) console.warn(lane, 'macOS restricted process inspection');
      console.log(lane, summary[0]);
    }
    console.log(lane, 'passed');
  });
}
