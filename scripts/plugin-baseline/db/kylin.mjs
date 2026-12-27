import assert from 'node:assert/strict';
import { setTimeout as sleep } from 'node:timers/promises';

// Kylin 4 exposes the JSON API used by the V1 driver. Its standalone image
// also starts HDFS, Hive, MySQL and ZooKeeper. Only publish the HTTP port,
// and give the whole fixture a fresh bridge with no other participants.
export const kylinFixture = [
  'apachekylin/apache-kylin-standalone:4.0.0@sha256:a52a723eb84981dd5e8082c368965af32a84972df4047643cc063562b314e97a',
  7070, 'ADMIN', 'learn_kylin',
];

export function startKylin(docker, name, args) {
  const network = docker(['network', 'create', name]);
  assert.match(network, /^[a-f0-9]{64}$/);
  try {
    return docker([
      'run', '--network', network, '--hostname=localhost', '--platform=linux/amd64',
      // Run Spark in the same VM. On ARM hosts, the standalone image's
      // x86-64 YARN workers can stall while localizing the Spark libraries.
      '--memory=8g', '--cpus=3', '--entrypoint=/bin/bash', ...args.slice(1),
      '-ec', 'echo "kylin.query.spark-conf.spark.master=local[2]" >> "$KYLIN_HOME/conf/kylin.properties"; exec /home/admin/entrypoint.sh',
    ]);
  } catch (error) {
    docker(['network', 'rm', network]);
    throw error;
  }
}

export async function prepareKylin(docker, id, address, password) {
  assert.match(address, /^127\.0\.0\.1:\d+$/);
  const [, , username, project] = kylinFixture;
  const request = async (path, credential, method = 'GET', body) => {
    const result = await fetch('http://' + address + '/kylin/api/' + path, {
      headers: {
        Authorization: 'Basic ' + Buffer.from(username + ':' + credential).toString('base64'),
        Accept: 'application/json',
        'Content-Type': 'application/json',
      },
      method, body: JSON.stringify(body),
      redirect: 'error',
      signal: AbortSignal.timeout(path === 'query' ? 90000 : 10000),
    });
    const text = await result.text();
    assert(result.ok, 'Kylin ' + path + ' returned HTTP ' + result.status);
    return text && JSON.parse(text);
  };
  // Use the image's bootstrap password only inside this fresh fixture. The
  // plugin receives a different generated password on every run.
  const bootstrap = 'KYLIN';
  const deadline = Date.now() + 12 * 60_000;
  while (Date.now() < deadline) {
    if (docker(['inspect', '--format', '{{.State.Running}}', id]) !== 'true')
      throw Error('Kylin stopped during startup');
    const projects = await request('projects', bootstrap).catch(() => undefined);
    if (Array.isArray(projects) && projects.some((p) => p.name === project)) {
      await request('user/password', bootstrap, 'PUT', {
        username, password: bootstrap, newPassword: password,
      });
      const current = await request('projects', password);
      assert(current.some((p) => p.name === project));
      // The image ships exactly 10,000 sales. Complete Spark's first, slow
      // query before opening the timed GPUI session.
      const warm = await request('query', password, 'POST', {
        project, sql: 'SELECT COUNT(*) AS records FROM KYLIN4.KYLIN_SALES',
      });
      assert.deepEqual(warm.results, [['10000']]);
      return;
    }
    await sleep(3000);
  }
  throw Error('Kylin sample project did not become available');
}

export async function kylin(driver, project) {
  const databases = await driver.listDatabases();
  assert(databases.some((db) => db.name === project));
  const tables = await driver.listTables(project, 'KYLIN4');
  assert(tables.some((table) => table.name === 'KYLIN_SALES'));
  const sales = await driver.getTableStructure(project, 'KYLIN4', 'KYLIN_SALES');
  assert(sales.columns.some((column) => column.name === 'TRANS_ID'));
  const read = async (sql) => (await driver.query(sql)).results[0].rows;
  assert.deepEqual(await read('SELECT COUNT(*) AS records FROM KYLIN4.KYLIN_SALES'), [['10000']]);
  assert.deepEqual(await read('SELECT ITEM_ID FROM KYLIN4.KYLIN_SALES WHERE TRANS_ID=0'), [['ITEM-JS83']]);
  // The upstream configuration explicitly disables non-SELECT pushdown.
  await assert.rejects(driver.query('CREATE TABLE fixture_read_only_check (id INT)'), /Not Supported SQL/);
  assert.deepEqual(await read("SELECT '已读取' AS label_text"), [['已读取']]);
}
