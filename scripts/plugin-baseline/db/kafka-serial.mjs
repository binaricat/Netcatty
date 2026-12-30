// Exercise the V1 driver with fragmented responses and a connection change.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { setImmediate as tick } from 'node:timers/promises';

const root = resolve(process.argv[2]);
const loader = createRequire(resolve(root, 'package.json'))('tsx/cjs/api');
const { KafkaDriver } = loader.require(resolve(root, 'src/drivers/kafkaDriver.ts'), import.meta.url);
const driver = new KafkaDriver();

async function open() {
  let response = Buffer.alloc(0);
  const stream = {
    writes: 0, closes: 0, fault: '',
    async write(bytes) {
      assert.equal(response.length, 0, 'second request before response consumed');
      const request = Buffer.from(bytes);
      const api = request.readInt16BE(4);
      assert([18, 3].includes(api));
      this.writes++;
      response = Buffer.alloc(8 + (api === 18 ? 6 : 12));
      response.writeInt32BE(response.length - 4, 0);
      response.writeInt32BE(request.readInt32BE(8) + Number(this.fault === 'wrong-id'), 4);
      if (this.fault === 'truncated') response = response.subarray(0, 7);
    },
    async read() {
      await tick();
      if (this.closes || !response.length) return null;
      const byte = response.subarray(0, 1);
      response = response.subarray(1);
      return byte;
    },
    async close() { this.closes++; },
  };
  await driver.connect({ host: '127.0.0.1' }, { connect: async () => stream });
  assert.equal(stream.writes, 2);
  return stream;
}

const first = await open();
const results = await Promise.all(Array.from({ length: 50 }, () => driver.listQueues()));
assert(results.every(rows => rows.length === 0));
assert.equal(first.writes, 52);
await driver.close();
assert.equal(first.closes, 1);

for (const fault of ['wrong-id', 'truncated']) {
  const stream = await open();
  stream.fault = fault;
  const [failed, queued] = await Promise.allSettled([driver.getOverview(), driver.listQueues()]);
  assert.match(failed.reason.message, fault === 'wrong-id' ? /correlationId mismatch/ : /Unexpected EOF/);
  assert.match(queued.reason.message, /not connected/);
  assert.equal(stream.writes, 3);
  assert.equal(stream.closes, 1);
  assert.equal(driver.connected, false);
}

const old = await open();
const stale = Promise.allSettled([driver.getOverview(), driver.listQueues()]);
await tick();
await driver.close();
const current = await open();
assert((await stale).every(r => r.status === 'rejected'));
assert.equal(old.writes, 3);
assert.equal(old.closes, 1);
assert.equal(current.writes, 2);
assert.deepEqual(await driver.listQueues(), []);
await driver.close();
assert.equal(current.closes, 1);
console.log('Kafka fragmented responses, frame errors and reconnect passed');
