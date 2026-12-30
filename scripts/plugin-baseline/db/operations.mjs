import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';

const key = 'baseline';
const values = ['before', '已编辑'];

async function eventually(read, check) {
  for (let n = 0; n < 100; n++) {
    const value = await read();
    if (check(value)) return;
    await sleep(100);
  }
  throw new Error('Server did not reflect the expected change');
}

export async function kv(driver) {
  for (const value of values) {
    await driver.putKey(key, value);
    // Nacos publishes to its local read cache asynchronously. Submit the
    // mutation once, then poll only the read until the published value arrives.
    if (driver.engine === 'nacos') {
      await eventually(() => driver.getKey(key), (entry) => entry?.value === value);
    } else {
      assert.equal((await driver.getKey(key))?.value, value);
    }
  }
  await driver.deleteKey(key);
  if (driver.engine === 'nacos') {
    await eventually(() => driver.getKey(key), (entry) => entry === null);
  } else {
    assert.equal(await driver.getKey(key), null);
  }
}

export async function search(driver) {
  const vector = [0.5, 0.5, 0.5, 0.5];
  const weaviate = driver.engine === 'weaviate';
  const index = weaviate ? 'Baseline' : key;
  const id = weaviate ? 'abceebd8-af8c-413d-b37b-c035898a61ec' : '1';
  const options = weaviate
    ? { vectorizer: 'none', properties: [{ name: 'title', dataType: ['text'] }] }
    : driver.engine === 'meilisearch'
      ? { primaryKey: 'id' }
      : driver.engine === 'milvus'
        ? { dimension: vector.length, autoID: false }
        : undefined;
  await driver.createIndex(index, options);
  await eventually(
    () => driver.listIndices(),
    (rows) => rows.some((row) => row.name === index),
  );
  const read = async () => (await driver.search(index, '')).documents;
  for (const title of values) {
    await driver.upsertDocument(index, { title, vector }, id);
    const field = driver.engine === 'hbase' ? 'cf:title' : 'title';
    await eventually(read, (docs) => docs.length === 1 && docs[0].source[field] === title);
  }
  await driver.deleteDocument(index, id);
  await eventually(read, (docs) => docs.length === 0);
  await driver.deleteIndex(index);
  await eventually(
    () => driver.listIndices(),
    (rows) => !rows.some((row) => row.name === index),
  );
}

export async function mq(driver) {
  await driver.createQueue(key);
  await eventually(
    () => driver.listQueues(),
    (rows) => rows.some((row) => row.name === key),
  );
  const payload = values[1] + randomUUID();
  const { routed } = await driver.publishMessage(key, payload);
  assert(routed);
  const messages = await driver.getMessages(key, { count: 1, requeue: false, timeoutMs: 2000 });
  assert.deepEqual(
    messages.map((m) => m.payload),
    [payload],
  );
  await driver.deleteQueue(key);
  await eventually(
    () => driver.listQueues(),
    (rows) => !rows.some((row) => row.name === key),
  );
}

export async function metrics(driver) {
  const { results } = await driver.query('vector(7)');
  assert.equal(results[0].rows[0][3], 7);
}

export async function kafka(driver) {
  // Request metadata to trigger automatic topic creation on the disposable broker.
  await eventually(
    () => driver.listPartitions(key),
    (rows) => rows.length > 0,
  );
  const payload = values[1] + randomUUID();
  assert((await driver.publishMessage(key, payload)).routed);
  const messages = await driver.getMessages(key, { count: 1, timeoutMs: 2000 });
  assert.equal(messages.at(-1)?.payload, payload);
}

// QuestDB does not support a conventional primary key or row DELETE. Truncate
// only the freshly-created table on this disposable, isolated instance.
export async function quest(driver) {
  const query = async (sql) => (await driver.query(sql)).results[0].rows;
  await query('CREATE TABLE baseline (id INT, title STRING)');
  await query("INSERT INTO baseline VALUES (1,'before')");
  assert.deepEqual(await query('SELECT title FROM baseline'), [[values[0]]]);
  await query("UPDATE baseline SET title='已编辑' WHERE id=1");
  assert.deepEqual(await query('SELECT title FROM baseline'), [[values[1]]]);
  await query('TRUNCATE TABLE baseline');
  assert.deepEqual(await query('SELECT title FROM baseline'), []);
  await query('DROP TABLE baseline');
}

export async function influx(driver) {
  await driver.query('CREATE DATABASE baseline');
  const read = async () => (await driver.query('SHOW DATABASES')).results[0].rows.flat();
  assert((await read()).includes('baseline'));
  await driver.query('DROP DATABASE baseline');
  assert(!(await read()).includes('baseline'));
}

// The stock in-memory connector supports table creation, appends and
// dropping a table. Do not count these as row updates or deletes.
export async function trino(driver) {
  const name = 'memory.default.gpui_sample';
  await driver.query('CREATE TABLE ' + name + ' (id INTEGER, title VARCHAR)');
  try {
    await driver.query("INSERT INTO " + name + " VALUES (1, '已写入')");
    assert.deepEqual((await driver.query('SELECT title FROM ' + name)).results[0].rows,[['已写入']]);
  } finally {
    await driver.query('DROP TABLE ' + name);
  }
  const rows = (await driver.query("SHOW TABLES FROM memory.default LIKE 'gpui_sample'")).results[0].rows;
  assert.deepEqual(rows, []);
}

export async function influx3(driver) {
  const data = (await driver.query("SELECT region, reading FROM sample")).results[0];
  assert.equal(data.rows.length,1);
  assert.deepEqual(data.rows[0].map(String).sort(),['37','north']);
}

export async function tdengine(driver) {
  const read = async (sql) => {
    const result = (await driver.query(sql)).results[0];
    if(result.error) throw new Error(result.error);
    return result.rows;
  };
  await read('CREATE TABLE sample (ts TIMESTAMP, title NCHAR(48))');
  try {
    for (const name of ['before','已编辑']) {
      await read("INSERT INTO sample VALUES (1767200000000,'"+name+"')");
      assert.deepEqual(await read('SELECT title FROM sample'),[[name]]);
    }
    await read('DELETE FROM sample WHERE ts=1767200000000');
    assert.deepEqual(await read('SELECT title FROM sample'),[]);
  } finally { await read('DROP TABLE sample'); }
}

// Manticore speaks the MySQL protocol. Use its native text index and
// replacement semantics rather than assuming relational DDL or a primary key.
export async function manticoresearch(driver) {
  async function query(sql) {
    const { results } = await driver.query(sql);
    assert.equal(results.length, 1);
    if (results[0].error) throw new Error(results[0].error);
    return results[0].rows;
  }
  await query('CREATE TABLE baseline (title text)');
  try {
    await query("INSERT INTO baseline (id, title) VALUES (1,'before')");
    assert.deepEqual(await query("SELECT title FROM baseline WHERE MATCH('before')"), [['before']]);
    await query("REPLACE INTO baseline (id, title) VALUES (1,'已编辑')");
    assert.deepEqual(await query('SELECT title FROM baseline'), [['已编辑']]);
    await query('DELETE FROM baseline WHERE id=1');
    assert.deepEqual(await query('SELECT title FROM baseline'), []);
  } finally {
    await query('DROP TABLE baseline');
  }
}
