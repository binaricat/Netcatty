// Real Electron transport and V1 driver; no profile, renderer or user endpoints.
// Run with the immutable V1 archive as cwd and its own tsx loader.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';
import { isolated } from './fixtures.mjs';

const plugin = process.env.NETCATTY_HOST_ROOT
  ? pathToFileURL(resolve(process.env.NETCATTY_HOST_ROOT, 'electron/plugins') + '/')
  : new URL('../../../../netcatty/electron/plugins/', import.meta.url);
const { PluginByteStreamService } = await import(new URL('byteStreamService.cjs', plugin));
const { PluginHostRpcRegistry } = await import(new URL('hostRpcRegistry.cjs', plugin));
const { PluginStreamRouter } = await import(new URL('streamRouter.cjs', plugin));
const { connectByteStream } = await import(new URL('runtime/byteStreamClient.mjs', plugin));
const { createPluginStreamEndpoint } = await import(new URL('runtime/pluginStreamEndpoint.mjs', plugin));
const { KafkaDriver } = await import(resolve('src/drivers/kafkaDriver.ts'));
const { createWorkbenchTransport } = await import(resolve('src/ui/transport.ts'));

function electronConnection(config) {
  assert.equal(config.host, '127.0.0.1');
  const endpoint = 'tcp://127.0.0.1:' + config.port;
  const identity = {
    pluginId: 'com.netcatty.stream-test', pluginVersion: '0.3.6', runtimeId: randomUUID(),
    runtimeKind: 'browser', sourceOwner: 'fixture-owner', sourceId: 'fixture', securityPrincipal: 'test',
    manifest: { features: { required: ['network.byte-streams'] }, permissions: { required: ['network.stream'] } },
  };
  const registry = new PluginHostRpcRegistry();
  const service = new PluginByteStreamService({
    database: {
      getActivePlugin: () => ({ enabled: true, source: { id: identity.sourceId } }),
      getRetainedPluginSource: () => ({ id: identity.sourceId }),
      privateOwner: () => identity.sourceOwner,
      publicPluginId: owner => owner === identity.sourceOwner ? identity.pluginId : null,
      recordSecurityAudit() {},
    },
    permissionEngine: {
      onDidRevoke: () => ({ dispose() {} }),
      async authorize(_context, grant) {
        assert.equal(grant.permission, 'network.stream');
        assert.deepEqual(grant.resources, [endpoint]);
        grant.validateBeforeGrant();
      },
    },
    runtimeSupervisor: {
      getRuntimeIdentity: () => identity,
      openStream: (_plugin, ...args) => host.openOutgoing(...args),
    },
  });
  service.register(registry);
  const routes = registry.createRoutes({ ...identity, assertCurrent() {} });
  // Route the actual frames in order, using the same in-process approach as
  // pluginStreamEndpoint.test.cjs. Neither the driver nor the broker is stubbed.
  let drain = Promise.resolve();
  const streams = createPluginStreamEndpoint({
    post(message) { drain = drain.then(() => host.accept(message)); },
  });
  const host = new PluginStreamRouter({
    send(message) { streams.accept(message); },
    onIncomingStream: routes.onIncomingStream,
  });
  const subscriptions = new Set();
  const client = {
    async request(name, params) {
      await drain;
      return routes.requestHandlers[name](params, { signal: new AbortController().signal });
    },
  };
  const transport = createWorkbenchTransport({
    connect: params => connectByteStream({
      client, streams, subscriptions, enabledFeatures: identity.manifest.features.required,
    }, params),
  });
  return {
    transport,
    async dispose() {
      try {
        await drain;
        assert.equal(subscriptions.size, 0);
        assert.equal(service.records.size, 0);
        assert.equal(service.broker.connections.size, 0);
        assert.equal(host.incoming.size + host.outgoing.size, 0);
      } finally {
        streams.close();
        host.close();
        service.shutdown();
      }
    },
  };
}

const topic = 'gpui_sample';
async function probe(config, concurrent) {
  const { transport, dispose } = electronConnection(config);
  const driver = new KafkaDriver();
  const payload = '已发送-' + randomUUID();
  const report = { concurrent, payload };
  try {
    await driver.connect(config, transport);
    await driver.listVhosts();
    // Same four calls as MqWorkbenchTab.refreshAll. Keep the errors that the
    // view replaces with empty lists, then check the next exchange separately.
    if (concurrent) {
      const batch = await Promise.allSettled([
        driver.getOverview(), driver.listQueues(), driver.listExchanges(), driver.listBindings(),
      ]);
      report.errors = batch.filter(r => r.status === 'rejected').map(r => r.reason.message);
      await Promise.allSettled([driver.listNodes(), driver.listConsumerGroups()]);
    } else {
      assert.equal((await driver.getOverview()).queueCount, 1);
      assert.equal((await driver.listQueues())[0].name, topic);
      await driver.listExchanges();
      await driver.listBindings();
      await driver.listNodes();
      await driver.listConsumerGroups();
    }
    try {
      report.routed = (await driver.publishMessage(topic, payload)).routed;
    } catch (error) {
      report.publishError = error.message;
    }
    return report;
  } finally {
    try { await driver.close(); } finally { await dispose(); }
  }
}

export async function readback(config, transport) {
  const reader = new KafkaDriver();
  try {
    await reader.connect(config, transport);
    for (let i = 0; i < 50; i++) {
      if ((await reader.listPartitions(topic)).length) break;
      await sleep(100);
    }
    const records = await reader.getMessages(topic, { count: 200, timeoutMs: 500 });
    return records.map(record => record.payload);
  } finally {
    await reader.close();
  }
}

// The local KRaft fixture checks all records independently after this run.
export async function verifyRepairedTransport(port) {
  assert(Number.isInteger(port) && port >= 1024 && port <= 65535);
  const config = { host: '127.0.0.1', port, engine: 'kafka', password: '' };
  const payloads = [];
  for (const concurrent of [false, true, true]) {
    const report = await probe(config, concurrent);
    if (concurrent) assert.deepEqual(report.errors, []);
    assert.equal(report.routed, true, report.publishError);
    payloads.push(report.payload);
  }
  return payloads;
}

if (import.meta.main) {
  await isolated('kafka', async (config, transport, assertReleased) => {
    assert.deepEqual(await readback(config, transport), []);
    assertReleased();
    const expected = [];
    for (const concurrent of [false, true]) {
      const report = await probe(config, concurrent);
      const stored = await readback(config, transport);
      assertReleased();
      console.log(JSON.stringify({ ...report, records: stored.length, delivered: stored.includes(report.payload) }));
      if (!concurrent) assert.equal(report.routed, true);
      expected.push(report.payload);
      assert.deepEqual(stored, expected);
      if (concurrent) {
        assert(report.errors.some(message => message.includes('does not allow concurrent reads')));
        assert.match(report.publishError, /correlationId mismatch/);
      }
    }
  });
}
