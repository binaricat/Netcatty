import assert from 'node:assert/strict';

// Only ephemeral ARM64 services. The PrestoSQL project changed its name
// to Trino after 350. Run that original release, not a substitute endpoint.
export const analyticsEngines = {
  prestosql: [
    'eclipse-temurin:11-jre@sha256:018cce17ccb96115bcdaa2d6d463d776a9342801825f5e60fe55d8adbed3eb95',
    8080, '', '',
  ],
  databend: [
    'datafuselabs/databend@sha256:847b20b0cfbadaa8dd87fc5c023db1d07042e9be6231dfc8303e75feefd94bf8',
    8000, 'probe', 'default',
  ],
  iotdb: [
    'apache/iotdb:1.3.4-standalone@sha256:c1d4f2a0d1c32167e903a7146ce6d25d1dedc1c59ed56f8b6ba1df565a514007',
    18080, 'root', '',
  ],
};

export const analyticsCommands = {
  prestosql: [
    'sh', '-ec',
    `cd /tmp
    curl -q -fsS --proto '=https' --max-filesize 496176052 --max-time 160 \
      -o presto.tar.gz https://maven-central.storage-download.googleapis.com/maven2/io/prestosql/presto-server/350/presto-server-350.tar.gz
    echo '6af31f00e7ce5c75d0ec16de891639f24bb51f5a8876edcbe213b6f63ce5c3d1a2fc4b65e04f9f0c7421f62ac4f242bb3e05b16c5eeebf16d686d2882fcaf333  presto.tar.gz' | sha512sum -c -
    tar -xzf presto.tar.gz
    cd presto-server-350
    mkdir -p etc/catalog
    echo 'coordinator=true
node-scheduler.include-coordinator=true
http-server.http.port=8080
discovery-server.enabled=true
discovery.uri=http://127.0.0.1:8080
query.max-memory=256MB
query.max-memory-per-node=128MB
query.max-total-memory-per-node=256MB' >etc/config.properties
    echo 'connector.name=memory' >etc/catalog/memory.properties
    exec java -Xmx1g -XX:ActiveProcessorCount=2 -Dnode.environment=baseline -Dnode.id=test \
      -Dnode.data-dir=/tmp/data -Dconfig=etc/config.properties -cp 'lib/*' io.prestosql.server.PrestoServer`,
  ],
  iotdb: [
    'bash', '-ec',
    `sed -i 's/^MEMORY_SIZE=.*/MEMORY_SIZE=384M/' /iotdb/conf/confignode-env.sh
    sed -i 's/^MEMORY_SIZE=.*/MEMORY_SIZE=768M/' /iotdb/conf/datanode-env.sh
    echo 'enable_rest_service=true' >>/iotdb/conf/iotdb-system.properties
    exec entrypoint.sh all`,
  ],
};

// Presto 350 returns starting=false several seconds before the memory
// connector has any workers. Probe an independent table, then remove it.
async function prestoReady(address) {
  const base = 'http://' + address;
  const request = {
    headers: { 'X-Presto-User': 'probe' },
    signal: AbortSignal.timeout(5000),
    redirect: 'error',
  };
  const info = await (await fetch(base + '/v1/info', request)).json();
  if (info.starting !== false || info.nodeVersion?.version !== '350') return false;
  const execute = async (sql) => {
    const response = await fetch(base + '/v1/statement', { ...request, method: 'POST', body: sql });
    let page = await response.json();
    for (let i = 0; page.nextUri && i < 12; i++) {
      const url = new URL(page.nextUri);
      assert(url.pathname.startsWith('/v1/statement/'));
      page = await (await fetch(base + url.pathname + url.search, request)).json();
    }
    return !page.nextUri && !page.error && page.stats?.state === 'FINISHED';
  };
  return await execute('CREATE TABLE IF NOT EXISTS memory.default.ready_probe (id INTEGER)') &&
    await execute('DROP TABLE memory.default.ready_probe');
}

export async function analyticsReady(engine, address, username, password) {
  if (engine === 'prestosql') return prestoReady(address);
  const request = async (path, sql, credential) => {
    const res = await fetch('http://' + address + path, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        authorization: 'Basic ' + Buffer.from(username + ':' + credential).toString('base64'),
      },
      body: JSON.stringify({ sql }),
      redirect: 'error',
      signal: AbortSignal.timeout(3000),
    });
    const body = await res.json();
    if (res.ok) return body;
  };
  if (engine === 'databend') {
    const value = await request('/v1/query', 'SELECT 1', password);
    return String(value?.data?.[0]?.[0]) === '1';
  }
  assert.equal(engine, 'iotdb');
  // Rotate the local instance's initial password before opening the workbench.
  assert.match(password, /^[a-f0-9]{32}$/);
  await request('/rest/v2/nonQuery', "ALTER USER root SET PASSWORD '" + password + "'", 'root');
  const value = await request('/rest/v2/query', 'SHOW VERSION', password);
  return Boolean(value?.values?.[0]?.[0]);
}

// Exercise plain SQL independently of catalog support in the table editor.
export async function sqlStatements(d) {
  if (d.engine === 'opengauss' || d.engine === 'kwdb') {
    if (d.engine === 'opengauss') await d.query('SET search_path TO public');
    await d.query('CREATE TABLE gpui_sample (id INTEGER PRIMARY KEY, title VARCHAR(50))');
  } else {
    assert.equal(d.engine, 'databend');
    await d.query('CREATE TABLE gpui_sample (id INT, title STRING)');
  }
  const read = async () => (await d.query('SELECT title FROM gpui_sample')).results[0].rows;
  try {
    await d.query("INSERT INTO gpui_sample VALUES (1,'before')");
    assert.deepEqual(await read(), [['before']]);
    await d.query("UPDATE gpui_sample SET title='已编辑' WHERE id=1");
    assert.deepEqual(await read(), [['已编辑']]);
    await d.query('DELETE FROM gpui_sample WHERE id=1');
    assert.deepEqual(await read(), []);
  } finally {
    await d.query('DROP TABLE gpui_sample');
  }
}

export async function iotdb(d) {
  await d.query('CREATE DATABASE root.gpui_sample');
  const read = async () => (await d.query('SELECT title FROM root.gpui_sample.test')).results[0].rows;
  try {
    for (const title of ['before', '已编辑']) {
      await d.query("INSERT INTO root.gpui_sample.test(timestamp,title) VALUES (1767200000000,'" + title + "')");
      assert.deepEqual((await read()).map((row) => row.at(-1)), [title]);
    }
    await d.query('DELETE FROM root.gpui_sample.test.title WHERE time=1767200000000');
    assert.deepEqual(await read(), []);
  } finally {
    await d.query('DROP DATABASE root.gpui_sample');
  }
}
