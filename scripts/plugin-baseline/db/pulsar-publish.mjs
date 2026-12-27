// Validate failed acknowledgments without asking a real broker to lose data.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';

const root = resolve(process.argv[2]);
const loader = createRequire(resolve(root, 'package.json'))('tsx/cjs/api');
const { MqHttpDriver } = loader.require(resolve(root, 'src/drivers/mqHttpDriver.ts'), import.meta.url);
const payload = '{"event":"已发送","id":17}';
const ok = { errorCode: 0, messageId: '10:1:-1' };
for (const engine of ['pulsar', 'mq', 'rabbitmq']) {
  let response;
  let status = 200;
  const sent = [];
  const driver = new MqHttpDriver(engine);
  await driver.connect({ engine, host: '127.0.0.1', apiKey: 'test' }, {
    async httpRequest(req) {
      if (req.method === 'GET') return { status: 200, body: Buffer.from('[]') };
      sent.push(req);
      return { status, body: Buffer.from(JSON.stringify(response)) };
    },
  });
  const send = () => driver.publishMessage('支付', payload, { routingKey: 'order-7', vhost: 'test/team' });
  if (engine === 'rabbitmq') {
    response = { routed: false };
    assert.deepEqual(await send(), { routed: false });
    assert.equal(JSON.parse(sent[0].body).payload, payload);
    assert.equal(JSON.parse(sent[0].body).routing_key, 'order-7');
    await driver.close();
    continue;
  }
  response = { messagePublishResults: [ok] };
  assert.deepEqual(await send(), { routed: true });
  assert.equal(sent.length, 1);
  assert.equal(sent[0].method, 'POST');
  assert.equal(new URL(sent[0].url).pathname, '/topics/persistent/test/team/' + encodeURIComponent('支付'));
  assert.equal(sent[0].headers.Authorization, 'Bearer test');
  assert.deepEqual(JSON.parse(sent[0].body), { messages: [{ payload, key: 'order-7' }] });
  await driver.publishMessage('plain', '');
  assert.deepEqual(JSON.parse(sent[1].body), { messages: [{ payload: '' }] });

  for (const results of [undefined, [], [null], [ok, ok], [{ errorCode: 0 }], [{ messageId: 'x' }]]) {
    response = { messagePublishResults: results };
    await assert.rejects(send(), /did not confirm/);
  }
  response = { messagePublishResults: [{ errorCode: 2, errorMsg: 'quota exceeded' }] };
  await assert.rejects(send(), /quota exceeded/);
  status = 403;
  response = { reason: 'forbidden' };
  await assert.rejects(send(), /forbidden/);
  assert.equal(sent.length, 10, 'one HTTP call per publish, including failure cases');
  await driver.close();
}
console.log('Pulsar, MQ and RabbitMQ publish checks passed');
