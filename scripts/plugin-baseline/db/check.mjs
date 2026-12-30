import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { iotdb, sqlStatements } from './analytics.mjs';
import { manticoresearch, kv, mq, search, kafka, metrics, quest, influx, trino, tdengine, influx3 } from './operations.mjs';
import { kylin } from './kylin.mjs';
import { available, isolated } from './fixtures.mjs';

const { isLiveSupportedEngine } = await import(resolve('src/ui/types.ts'));
const { drivers } = await import(resolve('src/driverRegistry.ts'));
const { createDriverAsync } = await import(resolve('src/drivers/lazyFactory.ts'));
const args = process.argv.slice(2);
const rounds = Number(process.env.NETCATTY_DB_ROUNDS || '1');
assert(Number.isInteger(rounds) && rounds >= 1 && rounds <= 1000);
const selected = args.length ? args : available;
assert(selected.every((engine) => available.includes(engine) || engine === 'catalog'));
assert.equal(new Set(drivers.map((d) => d.id)).size, 76);
for (const { id, label, wireFamily } of drivers) {
  assert(isLiveSupportedEngine(id), id + ' absent from the connection picker');
  const driver = await createDriverAsync(id);
  if (selected.includes('catalog')) console.log([id, label, wireFamily, driver.family].join('\t'));
  assert.equal(driver.family, wireFamily);
  assert(!driver.connected);
  await driver.close();
}

const before = 'before';
const after = '已编辑';
const table = 'baseline_items';

async function graph(d) {
  const a = (await d.createNode(['Item'], { name: before })).nodes[0];
  const b = (await d.createNode(['Item'], { name: 'other' })).nodes[0];
  assert.equal(a.properties.name, before);
  const edge = (await d.createRelationship(a.id, b.id, 'LINKS', { name: before })).relationships[0];
  const read = () => d.executeCypher('MATCH (n:Item)-[e:LINKS]->(m:Item) RETURN n,e,m');
  const initial = await read();
  assert.equal(initial.nodes.length, 2);
  assert.equal(initial.relationships[0].properties.name, before);
  assert.equal(initial.relationships[0].startNodeId, a.id);
  assert.equal(initial.relationships[0].endNodeId, b.id);
  await d.updateNode(a.id, { name: after });
  await d.updateRelationship(edge.id, { name: after });
  const edited = await read();
  assert.equal(edited.nodes.find((n) => n.id === a.id).properties.name, after);
  assert.equal(edited.relationships[0].properties.name, after);
  await d.deleteRelationship(edge.id);
  assert.equal((await read()).rowCount, 0);
  await d.deleteNode(a.id);
  await d.deleteNode(b.id);
  assert.equal((await d.executeCypher('MATCH (n:Item) RETURN n')).rowCount, 0);
}

async function sql(d, db, round) {
  const ch = d.family === 'clickhouse';
  const query = async (statement) => {
    const { results } = await d.query(statement);
    for (const result of results) if (result.error) throw new Error(result.error);
    return results[0]?.rows;
  };
  let columns = '(id INTEGER PRIMARY KEY, title VARCHAR(50))';
  if (d.engine === 'databend') columns = '(id INT, title STRING)';
  if (ch) columns = '(id Int32, title String) ENGINE = MergeTree ORDER BY id';
  if (d.family === 'cql') columns = '(id int PRIMARY KEY, title text)';
  if (d.engine === 'starrocks' || d.engine === 'doris') {
    const key = d.engine === 'doris' ? 'ENGINE=OLAP UNIQUE' : 'PRIMARY';
    columns = '(id INT NOT NULL, title VARCHAR(50)) ' + key +
      ' KEY(id) DISTRIBUTED BY HASH(id) BUCKETS 1 PROPERTIES ("replication_num"="1")';
  }
  // openGauss creates a schema named after the test account. The original
  // workbench explores public by default, so test that same schema here.
  if (d.engine === 'opengauss') await query('SET search_path TO public');
  await query('CREATE TABLE ' + table + ' ' + columns);
  const context = [
    db || 'main',
    d.family === 'postgres' ? 'public' : d.family === 'mssql' ? 'dbo' : '',
    table,
  ];
  if (process.env.NETCATTY_LIVE_NAVIGATOR === '1') {
    const list = await d.listTables(context[0], context[1]);
    if (d.engine === 'starrocks' && round === 1) {
      const types = await query(
        "SELECT TABLE_TYPE FROM INFORMATION_SCHEMA.TABLES WHERE TABLE_SCHEMA = 'probe' AND TABLE_NAME = 'baseline_items'",
      );
      console.error('Reported table types:', types);
      assert.deepEqual(types, [['TABLE']]);
      assert.equal(list.filter(t => t.name === table).length, 1, 'Expected a single OLAP table');
      await query('CREATE VIEW catalog_view AS SELECT id FROM ' + table);
      const visible = await d.listTables(...context.slice(0, 2));
      assert(!visible.some(t => t.name === 'catalog_view'), 'View appeared in table list');
      assert((await d.listViews(...context.slice(0, 2))).some(v => v.name === 'catalog_view'));
      await query('DROP VIEW catalog_view');
      console.log('StarRocks tables and views are listed separately');
    }
    assert(list.some((item) => item.name === table), 'Created table missing from listing');
  }
  const structure = await d.getTableStructure(...context);
  const apply = async (changes) => {
    const { statements } = d.generateBatchMutations(...context, structure, changes);
    assert.equal(statements.length, 1);
    const result = await d.applyBatchMutations(statements);
    assert.equal(result.applied, 1);
  };
  const read = async (expected) => {
    for (let i = 0; i < 60; i++) {
      const { rows } = await d.browseTable(...context);
      const actual = rows.map((r) => r[1]);
      if (!ch || JSON.stringify(expected) === JSON.stringify(actual) || i === 59) {
        assert.deepEqual(actual, expected);
        const raw = await query('SELECT title FROM ' + table);
        assert.deepEqual(
          raw.map((row) => row[0]),
          expected,
        );
        return;
      }
      await sleep(100);
    }
  };
  const keyValues = { id: 1 };
  await apply({ inserts: [{ values: { id: 1, title: before } }] });
  await read([before]);
  await apply({ updates: [{ keyValues, changes: { title: after } }] });
  await read([after]);
  await apply({ deletes: [{ keyValues }] });
  await read([]);
  await query('DROP TABLE ' + table);
}

// The key order intentionally differs from the physical column order.
// A compatibility fallback must not mark ordinary key fields as generated.
async function checkSerialMetadata(d, database) {
  await d.query('SET search_path TO public');
  await d.query('CREATE TABLE serial_probe (id SERIAL, code INTEGER, title VARCHAR(50), PRIMARY KEY (code, id))');
  const metadata = await d.getTableStructure(database, 'public', 'serial_probe');
  const gauss = d.engine === 'opengauss';
  if (!gauss) {
    const table = (await d.listTables(database, 'public')).find(t => t.name === 'serial_probe');
    assert(table);
    assert.equal(table.sizeBytes, undefined);
    assert.equal(metadata.columns[0].defaultValue, 'unique_rowid()');
  }
  assert.deepEqual(metadata.columns.map(c => [
    c.name, c.isAutoIncrement, c.isPrimaryKey, c.primaryKeyOrdinal,
  ]), [
    ['id', gauss, true, 2],
    ['code', false, true, 1],
    ['title', false, false, undefined],
  ]);
  await d.query('INSERT INTO serial_probe (code) VALUES (8)');
  const { results } = await d.query('SELECT id, code FROM serial_probe');
  if (gauss) assert.deepEqual(results[0].rows, [[1, 8]]);
  else {
    const [[id, code]] = results[0].rows;
    assert.equal(typeof id, 'string');
    assert(BigInt(id) > BigInt(Number.MAX_SAFE_INTEGER));
    const text = await d.query('SELECT CAST(id AS TEXT) FROM serial_probe');
    assert.deepEqual(text.results[0].rows, [[id]]);
    assert.equal(Number(code), 8);
  }
  await d.query('DROP TABLE serial_probe');
  console.log(d.engine, 'SERIAL and composite key order verified');
}

async function redis(d) {
  await d.setString(table, before);
  assert.equal(await d.getString(table), before);
  await d.setString(table, after);
  assert.equal(await d.getString(table), after);
  assert.equal(await d.deleteKeys([table]), 1);
  assert.equal(await d.getString(table), null);
}

async function mongo(d, db) {
  const filter = { _id: 1 };
  const read = async () => (await d.find(db, table, { filter })).documents.map((o) => o.title);
  await d.insertOne(db, table, { ...filter, title: before });
  assert.deepEqual(await read(), [before]);
  await d.updateOne(db, table, filter, { $set: { title: after } });
  assert.deepEqual(await read(), [after]);
  await d.deleteOne(db, table, filter);
  assert.deepEqual(await read(), []);
}

for (const engine of selected.filter((e) => e !== 'catalog')) {
  console.error(engine, 'starting');
  try {
    await isolated(engine, async (config, transport, assertReleased) => {
      async function cycle(round) {
        const d = await createDriverAsync(config.engine);
        try {
          const info = await d.connect(config, transport);
          const test = await d.testConnection();
          assert(test.ok);
          if (engine === 'etcd-2') assert.equal(info.serverVersion, 'etcd v2 (2.3.8)');
          if (engine === 'mongodb-legacy-4') assert.equal(info.serverVersion, '4.4.29');
          if (config.engine === 'opentenbase') {
            assert.match(test.serverVersion, /OpenTenBase_v5\.0/);
            if (round === 1) console.error('Product:', test.serverVersion);
          }
          if (config.engine === 'cloudberry') {
            assert.match(test.serverVersion, /Apache Cloudberry 2\.2\.0-incubating/);
            if (round === 1) console.error('Product:', test.serverVersion);
          }
          if (config.engine === 'opengauss' || config.engine === 'kwdb') {
            assert.match(test.serverVersion, config.engine === 'kwdb' ? /KaiwuDB/ : /openGauss/);
            if (round === 1) console.error('Product:', test.serverVersion);
          }
          if (config.engine === 'cockroachdb') {
            assert.match(test.serverVersion, /CockroachDB/);
            if (round === 1) console.error('Product:', test.serverVersion);
          }
          if (config.engine === 'sqlserver') {
            assert.match(test.serverVersion, /Microsoft SQL Server 2022/);
            if (round === 1) console.error('Product:', test.serverVersion);
          }
          if (round === 1) console.error(engine, 'connected', info.serverVersion);
          if (config.engine === 'neo4j') assert.equal(d.transportProtocol, config.protocol ?? 'bolt');
          if (round === 1 && (engine === 'opengauss' ||
              (['kwdb', 'cockroachdb'].includes(engine) && process.env.NETCATTY_LIVE_NAVIGATOR === '1'))) {
            await checkSerialMetadata(d, config.database);
          }
          const action =
            { 'opengauss-sql': sqlStatements, 'kwdb-sql': sqlStatements, databend: sqlStatements }[engine] ??
            { kylin, prestosql: trino, iotdb, manticoresearch, tdengine, influxdb3:influx3, trino, victoriametrics: metrics, kafka, questdb: quest, influxdb: influx }[config.engine] ??
            { graph, mongodb: mongo, redis, kv, mq, search }[d.family] ??
            sql;
          if (action === sql) await sql(d, config.database, round);
          else await action(d, config.database);
          if (engine === 'databend') await sql(d, config.database);
        } finally {
          await d.close();
          assert(!d.connected);
        }
        assertReleased?.();
        return new WeakRef(d);
      }
      const previous = [];
      for (let round = 1; round <= rounds; round++) {
        previous.push(await cycle(round));
        if (round % 10 === 0 || round === rounds) {
          // WeakRef targets stay live through the current job. Yield twice to
          // allow close callbacks to finish before testing for retained drivers.
          await sleep(10);
          global.gc();
          await sleep(10);
          global.gc();
          assert.equal(previous.filter((ref) => ref.deref()).length, 0, 'Retained closed driver');
          previous.length = 0;
          const { heapUsed, external, rss } = process.memoryUsage();
          console.error(engine, round, { heapUsed, external, rss });
        }
      }
    });
    console.log(engine, 'PASS', 'operation, readback, close', rounds);
  } catch (error) {
    console.error(engine, 'FAIL', error.stack.split('\n').slice(0, 9).join('\n'));
    process.exitCode = 1;
  }
}
