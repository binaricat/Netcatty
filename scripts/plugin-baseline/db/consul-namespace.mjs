// Run against the extracted V1 source with consul-community.patch applied.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const root = resolve(process.argv[2]);
const loader = createRequire(resolve(root, 'package.json'))('tsx/cjs/api');
const { KvHttpDriver } = loader.require(resolve(root, 'src/drivers/kvHttpDriver.ts'), import.meta.url);
const driver = new KvHttpDriver('consul');
const rejection = 'Invalid query parameter: "ns" - Namespaces are a Consul Enterprise feature';

async function check(discovery, probe, configured, requested, expected) {
  const calls = [];
  const transport = {
    async httpRequest({ url, method }) {
      const { pathname, searchParams } = new URL(url);
      calls.push([method, searchParams.get('ns')]);
      let status = 200;
      let body = '{}';
      if (pathname === '/v1/namespaces') {
        status = discovery;
        body = '[{"Name":"default"},{"Name":"team"}]';
      } else if (pathname === '/v1/catalog/services' && calls.length === 3) {
        status = 400;
        body = probe;
      }
      return { status, body: Buffer.from(body) };
    },
  };
  await driver.connect({ engine: 'consul', host: 'localhost', namespace: configured }, transport);
  const namespaces = await driver.listNamespaces();
  if (discovery === 200) assert.deepEqual(namespaces.map(n => n.id), ['default', 'team']);
  assert.equal(calls.length, discovery === 404 && !configured ? 3 : 2);
  calls.length = 0;
  const options = { namespace: requested };
  await driver.listKeys('', options);
  await driver.getKey('key', options);
  await driver.putKey('key', 'value', options);
  await driver.deleteKey('key', options);
  await driver.listServices(options);
  assert.deepEqual(calls, ['GET', 'GET', 'PUT', 'DELETE', 'GET'].map(m => [m, expected]));
}

await check(404, rejection, undefined, 'default', null);
await check(200, rejection, undefined, 'default', 'default');
await check(404, rejection, undefined, 'team', 'team');
await check(404, rejection, 'default', 'default', 'default');
await check(404, rejection, 'team', undefined, 'team');
await check(404, 'Bad request', undefined, 'default', 'default');
await check(403, rejection, undefined, 'default', 'default');
await check(500, rejection, undefined, 'default', 'default');
console.log('Consul namespace checks passed');
