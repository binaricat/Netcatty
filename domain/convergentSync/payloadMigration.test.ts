import assert from 'node:assert/strict';
import test from 'node:test';

import { sanitizeHost } from '../host.ts';
import type { SyncFileMeta, SyncPayload } from '../sync.ts';
import {
  applyConvergentMutations,
  assertConvergentSyncWriteCompatible,
  applyLegacySyncPayload,
  cloudSyncPayloadsEqual,
  createConvergentSyncEnvelope,
  createConvergentSyncStateFromPayload,
  diffLegacySyncPayload,
  dotKey,
  hydrateConvergentSyncEnvelope,
  materializeSyncPayloadFromConvergentState,
  mergeConvergentSyncStates,
  planConvergentSyncMigration,
  refreshConvergentSyncMigrationPlan,
  resolveConvergentFieldConflict,
  serializeConvergentSyncState,
  validateConvergentSyncPayload,
  withConvergentSyncEnvelope,
  createConvergentSyncState,
} from './index.ts';

const NOW = 1_700_000_000_000;

function payload(label = 'Production'): SyncPayload {
  return {
    hosts: [{
      id: 'host-1',
      label,
      hostname: 'example.com',
      username: 'root',
      tags: ['prod'],
      os: 'linux',
      password: 'host-secret',
    }],
    keys: [{
      id: 'key-1',
      label: 'Deploy key',
      type: 'ED25519',
      privateKey: 'private-secret',
      source: 'imported',
      category: 'key',
      created: NOW,
    }],
    identities: [],
    proxyProfiles: [],
    snippets: [],
    customGroups: ['prod'],
    snippetPackages: [],
    notes: [],
    noteGroups: [],
    portForwardingRules: [],
    groupConfigs: [],
    settings: {
      theme: 'dark',
      ai: { providers: [{ id: 'provider-1', apiKey: 'api-secret' }] },
    },
    syncedAt: NOW,
  };
}

function emptyPayload(settings?: SyncPayload['settings']): SyncPayload {
  return {
    hosts: [],
    keys: [],
    identities: [],
    proxyProfiles: [],
    snippets: [],
    customGroups: [],
    snippetPackages: [],
    notes: [],
    noteGroups: [],
    portForwardingRules: [],
    groupConfigs: [],
    settings,
    syncedAt: NOW,
  };
}

function meta(overrides: Partial<SyncFileMeta> = {}): SyncFileMeta {
  return {
    version: 1,
    updatedAt: NOW,
    deviceId: 'remote-device',
    appVersion: '1.0.0',
    iv: 'iv',
    salt: 'salt',
    algorithm: 'AES-256-GCM',
    kdf: 'PBKDF2',
    ...overrides,
  };
}

for (const [existingV2, trusted] of [[false, true], [true, true], [false, false], [true, false]]) {
  test(`${existingV2 ? 'v2 join' : 'v1 migration'} preserves independent chat turns ${trusted ? 'with' : 'without'} a trusted vault baseline`, () => {
    const baseline = payload();
    const session = (ids: string[], updatedAt: number): NonNullable<SyncPayload['aiSessions']>[number] => ({
      id: 'chat', title: 'Chat', agentId: 'catty', scope: { type: 'global' }, createdAt: NOW, updatedAt,
      messages: ids.map((id, index) => ({ id, role: 'user', content: id, timestamp: NOW + index })),
    });
    baseline.aiSessions = [session(['first'], NOW)];
    const local = { ...baseline, aiSessions: [session(['first', 'local'], NOW + 1)] };
    const remote = { ...baseline, aiSessions: [session(['first', 'remote'], NOW + 2)] };
    const state = createConvergentSyncStateFromPayload(remote, 'remote', NOW);
    const remotePayload = existingV2
      ? withConvergentSyncEnvelope(state, { syncedAt: NOW, aiSessions: remote.aiSessions })
      : remote;
    const plan = planConvergentSyncMigration({
      localPayload: local, localTrustedBaseline: trusted ? baseline : null,
      providers: [{ provider: 'github', status: 'ready', meta: meta(existingV2 ? { syncSchemaVersion: 2 } : {}), payload: remotePayload, trustedBaseline: trusted ? baseline : null }],
      deviceId: 'local', now: NOW + 3,
    });
    assert.equal(plan.preview.canInitialize, true, plan.preview.blockedReasons.join('; '));
    assert.deepEqual(new Set(plan.payload?.aiSessions?.[0].messages.map((message) => message.id)), new Set(['first', 'local', 'remote']));
    assert.equal(plan.payload?.convergentSync?.state.collections.aiSessions, undefined);
    assert.ok(validateConvergentSyncPayload({ syncSchemaVersion: 2 }, plan.payload!));
  });
}

for (const existingV2 of [false, true]) {
  test(`${existingV2 ? 'v2 join' : 'v1 migration'} adopts a cloud vault while keeping fresh local chats`, () => {
    const local = emptyPayload();
    local.aiSessions = [{ id: 'local-chat', title: 'Local', agentId: 'catty', scope: { type: 'global' }, createdAt: NOW, updatedAt: NOW, messages: [] }];
    const cloud = payload();
    const state = createConvergentSyncStateFromPayload(cloud, 'remote', NOW);
    const plan = planConvergentSyncMigration({
      localPayload: local, localTrustedBaseline: null,
      providers: [{ provider: 'github', status: 'ready', meta: meta(existingV2 ? { syncSchemaVersion: 2 } : {}), payload: existingV2 ? withConvergentSyncEnvelope(state, { syncedAt: NOW }) : cloud, trustedBaseline: null }],
      deviceId: 'local', now: NOW + 1,
    });
    assert.equal(plan.preview.canInitialize, true, plan.preview.blockedReasons.join('; '));
    assert.deepEqual(plan.payload?.hosts, cloud.hosts);
    assert.deepEqual(plan.payload?.aiSessions, local.aiSessions);
  });

  test(`${existingV2 ? 'v2 join' : 'v1 migration'} honors preservation when one source deleted a host`, () => {
    const baseline = payload();
    baseline.hosts.push({ ...baseline.hosts[0], id: 'survivor', label: 'Survivor' });
    const smaller = { ...baseline, hosts: baseline.hosts.slice(0, 1) };
    const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
    const remotePayload = existingV2
      ? withConvergentSyncEnvelope(applyLegacySyncPayload(state, baseline, smaller, 'remote', NOW + 1), { syncedAt: NOW })
      : baseline;
    const plan = planConvergentSyncMigration({
      localPayload: existingV2 ? baseline : smaller, localTrustedBaseline: baseline,
      providers: [{ provider: 'github', status: 'ready', meta: meta(existingV2 ? { syncSchemaVersion: 2 } : {}), payload: remotePayload, trustedBaseline: baseline }],
      deviceId: 'local', now: NOW + 3, preserveDeletions: true,
    });
    assert.equal(plan.preview.canInitialize, true, plan.preview.blockedReasons.join('; '));
    assert.deepEqual(plan.payload?.hosts.map((host) => host.id).sort(), ['host-1', 'survivor']);
  });
}

test('encrypted envelope omits materialized winner values and hydrates exactly', () => {
  const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  const envelope = createConvergentSyncEnvelope(state, materialized);
  const envelopeJson = JSON.stringify(envelope);

  assert.equal(envelopeJson.includes('host-secret'), false);
  assert.equal(envelopeJson.includes('private-secret'), false);
  assert.equal(envelopeJson.includes('api-secret'), false);
  assert.match(JSON.stringify(materialized), /private-secret/);
  assert.equal(
    serializeConvergentSyncState(hydrateConvergentSyncEnvelope(envelope, materialized)),
    serializeConvergentSyncState(state),
  );
});

test('envelope creation and hydration reject a materialized snapshot that disagrees with state', () => {
  const state = createConvergentSyncStateFromPayload(payload('State value'), 'device-a', NOW);
  const mismatched = payload('Different snapshot value');
  assert.throws(
    () => createConvergentSyncEnvelope(state, mismatched),
    /does not match its materialized v1 snapshot/,
  );
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  const envelope = createConvergentSyncEnvelope(state, materialized);
  const damaged = structuredClone(envelope);
  const labelRegister = damaged.state.collections.hosts.entities['host-1'].fields.label;
  const selected = labelRegister.candidates.find(
    (candidate) => 'materialized' in candidate && candidate.materialized === true,
  );
  assert.ok(selected);
  const damagedCandidate = selected as unknown as { materialized?: true; value?: string };
  delete damagedCandidate.materialized;
  damagedCandidate.value = 'Envelope-only value';
  assert.throws(
    () => hydrateConvergentSyncEnvelope(damaged, materialized),
    /does not match its materialized v1 snapshot/,
  );
});

test('poisoned enc:v1 secrets still round-trip through convergent envelope validation', () => {
  // Materialize must preserve device-bound ciphertext that already lives in the
  // CRDT + v1 snapshot pair. Stripping here would make decrypt/hydrate reject
  // the exact poisoned v2 clouds #2702 needs to recover from.
  const completeBlob = Buffer.alloc(19, 0);
  Buffer.from('v10', 'utf8').copy(completeBlob, 0);
  const ENC = `enc:v1:${completeBlob.toString('base64')}`;
  const poisoned = payload();
  poisoned.hosts = [{ ...poisoned.hosts[0]!, password: ENC }];
  poisoned.keys = [{ ...poisoned.keys[0]!, privateKey: ENC }];

  const state = createConvergentSyncStateFromPayload(poisoned, 'device-a', NOW);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  assert.equal(materialized.hosts[0]?.password, ENC);
  assert.equal(materialized.keys[0]?.privateKey, ENC);

  const envelope = createConvergentSyncEnvelope(state, materialized);
  assert.equal(
    serializeConvergentSyncState(hydrateConvergentSyncEnvelope(envelope, materialized)),
    serializeConvergentSyncState(state),
  );
});

test('envelope maps preserve prototype-like entity, field, setting, and string identifiers', () => {
  const specialObject = JSON.parse('{"id":"__proto__","constructor":"safe"}') as {
    id: string;
    constructor: string;
  };
  const state = applyConvergentMutations(createConvergentSyncState(), 'device-a', [
    {
      kind: 'entity-upsert',
      collection: 'hosts',
      entityId: '__proto__',
      value: specialObject,
      position: 0,
    },
    { kind: 'setting-set', path: ['__proto__'], value: 'safe-setting' },
    { kind: 'string-entry-add', collection: 'customGroups', value: '__proto__', position: 0 },
  ], NOW);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  const envelope = createConvergentSyncEnvelope(state, materialized);
  const hydrated = hydrateConvergentSyncEnvelope(
    JSON.parse(JSON.stringify(envelope)),
    JSON.parse(JSON.stringify(materialized)),
  );

  assert.equal(serializeConvergentSyncState(hydrated), serializeConvergentSyncState(state));
});

test('envelope retains concurrent alternatives while the selected winner remains materialized', () => {
  const base = createConvergentSyncStateFromPayload(payload('Base'), 'seed', NOW);
  const left = applyConvergentMutations(base, 'device-a', [{
    kind: 'entity-field-set',
    collection: 'hosts',
    entityId: 'host-1',
    field: 'label',
    value: 'Left alternative',
  }], NOW + 1);
  const right = applyConvergentMutations(base, 'device-z', [{
    kind: 'entity-field-set',
    collection: 'hosts',
    entityId: 'host-1',
    field: 'label',
    value: 'Right winner',
  }], NOW + 1);
  const state = mergeConvergentSyncStates(left, right);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW + 1 });
  const envelopeJson = JSON.stringify(createConvergentSyncEnvelope(state, materialized));

  assert.match(envelopeJson, /Left alternative/);
  assert.equal(envelopeJson.includes('Right winner'), false);
});

test('schema validation fails closed for missing, mismatched, future, and damaged envelopes', () => {
  const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
  const v2 = withConvergentSyncEnvelope(state, { syncedAt: NOW });
  assert.equal(
    serializeConvergentSyncState(validateConvergentSyncPayload(meta({ syncSchemaVersion: 2 }), v2)!),
    serializeConvergentSyncState(state),
  );
  assert.throws(
    () => validateConvergentSyncPayload(meta(), v2),
    /without schema metadata/,
  );
  assert.throws(
    () => validateConvergentSyncPayload(meta({ syncSchemaVersion: 2 }), payload()),
    /missing its convergent envelope/,
  );
  assert.throws(
    () => validateConvergentSyncPayload(
      { ...meta(), syncSchemaVersion: 3 } as unknown as SyncFileMeta,
      payload(),
    ),
    /Unsupported sync schema version/,
  );
  const damaged = structuredClone(v2);
  damaged.convergentSync!.state.vector['device-a'] = 999;
  assert.throws(
    () => validateConvergentSyncPayload(meta({ syncSchemaVersion: 2 }), damaged),
    /not witnessed|cover every counter/,
  );
});

test('legacy writers cannot silently overwrite convergent or future cloud schemas', () => {
  const state = createConvergentSyncStateFromPayload(payload(), 'device-a', NOW);
  const v2 = withConvergentSyncEnvelope(state, { syncedAt: NOW });
  assert.doesNotThrow(() => assertConvergentSyncWriteCompatible(meta(), payload()));
  assert.doesNotThrow(() => assertConvergentSyncWriteCompatible(
    meta({ syncSchemaVersion: 2 }),
    v2,
  ));
  assert.throws(
    () => assertConvergentSyncWriteCompatible(meta({ syncSchemaVersion: 2 }), payload()),
    /Enable or migrate convergent sync/,
  );
  assert.throws(
    () => assertConvergentSyncWriteCompatible(
      { syncSchemaVersion: 3 } as unknown as SyncFileMeta,
      v2,
    ),
    /unsupported sync schema/,
  );
});

test('cloudSyncPayloadsEqual ignores lastConnectedAt telemetry', () => {
  const left = payload();
  const right = {
    ...payload(),
    hosts: [{ ...payload().hosts[0], lastConnectedAt: NOW }],
  };

  assert.equal(cloudSyncPayloadsEqual(left, right), true);
});

test('createConvergentSyncStateFromPayload does not persist lastConnectedAt', () => {
  const withTelemetry = {
    ...payload(),
    hosts: [{ ...payload().hosts[0], lastConnectedAt: NOW }],
  };
  const state = createConvergentSyncStateFromPayload(withTelemetry, 'device-a', NOW);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });

  assert.equal(materialized.hosts[0].lastConnectedAt, undefined);
  assert.equal('lastConnectedAt' in materialized.hosts[0], false);
});

test('diffLegacySyncPayload ignores lastConnectedAt-only host changes', () => {
  const baseline = payload();
  const legacy = {
    ...payload(),
    hosts: [{ ...payload().hosts[0], lastConnectedAt: NOW + 1 }],
  };

  assert.deepEqual(diffLegacySyncPayload(baseline, legacy), []);
});

test('convergent sync strips and ignores device-local managedSourceId (#4976)', () => {
  const baseline = payload();
  const withManagedSource = {
    ...payload(),
    hosts: [{ ...payload().hosts[0], managedSourceId: 'device-local-source' }],
  };

  assert.equal(cloudSyncPayloadsEqual(baseline, withManagedSource), true);
  assert.deepEqual(diffLegacySyncPayload(baseline, withManagedSource), []);

  const state = createConvergentSyncStateFromPayload(withManagedSource, 'device-a', NOW);
  const materialized = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  assert.equal(materialized.hosts[0].managedSourceId, undefined);
  assert.equal('managedSourceId' in materialized.hosts[0], false);
});

test('trusted legacy diff becomes causal CRDT writes without carrying transport metadata', () => {
  const baseline = payload('Before');
  const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const legacy = {
    ...payload('After'),
    keys: [],
    syncedAt: NOW + 100,
  };
  const next = applyLegacySyncPayload(
    state,
    baseline,
    legacy,
    'legacy:github:remote-device',
    NOW + 100,
  );
  const materialized = materializeSyncPayloadFromConvergentState(next, { syncedAt: NOW + 100 });

  assert.equal(materialized.hosts[0].label, 'After');
  assert.deepEqual(materialized.keys, []);
  assert.equal(cloudSyncPayloadsEqual(materialized, legacy), true);
});

test('payload and legacy conversion normalize undefined fields with JSON semantics', () => {
  const baseline = payload('Before');
  baseline.hosts = [sanitizeHost({
    ...baseline.hosts[0],
    proxyConfig: {
      type: 'http',
      host: 'proxy.example.com',
      port: 8080,
      username: undefined,
    },
  })];
  assert.equal(Object.hasOwn(baseline.hosts[0], 'iconMode'), true);
  assert.equal(Object.hasOwn(baseline.hosts[0].proxyConfig!, 'username'), true);

  const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const initial = materializeSyncPayloadFromConvergentState(state, { syncedAt: NOW });
  assert.equal(Object.hasOwn(initial.hosts[0], 'iconMode'), false);
  assert.equal(Object.hasOwn(initial.hosts[0].proxyConfig!, 'username'), false);

  const legacy: SyncPayload = {
    ...baseline,
    hosts: [{ ...baseline.hosts[0], label: 'After' }],
    syncedAt: NOW + 1,
  };
  const next = applyLegacySyncPayload(
    state,
    baseline,
    legacy,
    'legacy:github:remote-device',
    NOW + 1,
  );
  const materialized = materializeSyncPayloadFromConvergentState(next, { syncedAt: NOW + 1 });

  assert.equal(materialized.hosts[0].label, 'After');
  assert.equal(Object.hasOwn(materialized.hosts[0], 'iconMode'), false);
  assert.equal(Object.hasOwn(materialized.hosts[0].proxyConfig!, 'username'), false);
});

test('trusted legacy diff treats own undefined optional fields as omitted', () => {
  const baseline = payload();
  baseline.identities = [{
    id: 'identity-1',
    label: 'Production identity',
    username: 'root',
    authMethod: 'password',
    password: 'identity-secret',
    created: NOW,
  }];
  baseline.noteGroups = ['operations'];
  const legacy = {
    ...baseline,
    identities: undefined,
    noteGroups: undefined,
    settings: undefined,
    syncedAt: NOW + 1,
  } as unknown as SyncPayload;

  assert.deepEqual(diffLegacySyncPayload(baseline, legacy), []);

  const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const next = applyLegacySyncPayload(
    state,
    baseline,
    legacy,
    'legacy:github:remote-device',
    NOW + 1,
  );
  const materialized = materializeSyncPayloadFromConvergentState(next, { syncedAt: NOW + 1 });

  assert.equal(materialized.identities?.[0]?.id, 'identity-1');
  assert.deepEqual(materialized.noteGroups, ['operations']);
  assert.equal(materialized.settings?.theme, 'dark');
});

test('legacy browser clients cannot erase host browser bookmarks they do not know about', () => {
  const baseline = payload();
  baseline.browserBookmarks = [{
    id: 'bookmark-1', title: 'Dashboard', url: 'https://dashboard.example/',
    scope: 'host', hostId: 'host-1', icon: 'D', color: '#247969',
    order: 0, createdAt: NOW, updatedAt: NOW,
  }];
  const legacy = { ...baseline };
  delete legacy.browserBookmarks;

  assert.deepEqual(diffLegacySyncPayload(baseline, legacy), []);
  const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const next = applyLegacySyncPayload(state, baseline, legacy, 'legacy-device', NOW + 1);
  assert.deepEqual(materializeSyncPayloadFromConvergentState(next, { syncedAt: NOW + 1 }).browserBookmarks, baseline.browserBookmarks);
});

test('payload conversion still rejects entities that JSON cannot serialize', () => {
  const invalid = payload();
  const circular: Record<string, unknown> = {};
  circular.self = circular;
  (invalid.hosts[0] as unknown as Record<string, unknown>).invalid = circular;

  assert.throws(
    () => createConvergentSyncStateFromPayload(invalid, 'seed', NOW),
    /cannot be represented as JSON/,
  );
});

test('trusted legacy diff preserves reorder-only entity and string collection edits', () => {
  const baseline = payload();
  baseline.hosts.push({
    ...baseline.hosts[0],
    id: 'host-2',
    label: 'Staging',
    hostname: 'staging.example.com',
  });
  baseline.customGroups = ['prod', 'staging'];
  const state = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const legacy: SyncPayload = {
    ...baseline,
    hosts: [baseline.hosts[1], baseline.hosts[0]],
    customGroups: ['staging', 'prod'],
    syncedAt: NOW + 1,
  };

  const next = applyLegacySyncPayload(
    state,
    baseline,
    legacy,
    'legacy:github:remote-device',
    NOW + 1,
  );
  const materialized = materializeSyncPayloadFromConvergentState(next, { syncedAt: NOW + 1 });

  assert.deepEqual(materialized.hosts.map((host) => host.id), ['host-2', 'host-1']);
  assert.deepEqual(materialized.customGroups, ['staging', 'prod']);
  assert.equal(cloudSyncPayloadsEqual(materialized, legacy), true);
});

test('v1-only migration previews and creates a backward-compatible v2 payload', () => {
  const local = payload();
  const remote = {
    ...payload(),
    snippets: [{ id: 'snippet-1', label: 'List', command: 'ls' }],
  };
  const plan = planConvergentSyncMigration({
    localPayload: local,
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: remote,
      trustedBaseline: local,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.equal(plan.preview.oldClientCompatibility, 'materialized-v1-snapshot');
  assert.equal(plan.payload?.snippets.length, 1);
  assert.equal(plan.payload?.convergentSync?.schemaVersion, 2);
});

test('a fresh entity-empty device adopts v1 cloud settings instead of merging local defaults', () => {
  const remote = payload('Remote');
  remote.settings = { theme: 'dark' };
  const plan = planConvergentSyncMigration({
    localPayload: emptyPayload({ theme: 'light' }),
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: remote,
      trustedBaseline: null,
    }],
    deviceId: 'fresh-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.equal(plan.payload?.hosts[0].label, 'Remote');
  assert.equal(plan.payload?.settings?.theme, 'dark');
});

test('v1-only migration blocks divergent provider data without a trusted baseline', () => {
  const local = payload('Stale local host');
  const remote = emptyPayload();
  const plan = planConvergentSyncMigration({
    localPayload: local,
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: remote,
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, false);
  assert.match(plan.preview.blockedReasons.join(' '), /github: no trusted legacy baseline/);
  assert.equal(plan.payload, null);
});

test('v1-only migration accepts matching provider data without a trusted baseline', () => {
  const local = payload('Matching host');
  const plan = planConvergentSyncMigration({
    localPayload: local,
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: structuredClone(local),
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.equal(plan.payload?.hosts[0]?.label, 'Matching host');
});

test('a fresh device still blocks a shrunk v1 provider used as the migration seed', () => {
  const baseline = payload('Base');
  baseline.hosts = Array.from({ length: 4 }, (_, index) => ({
    ...baseline.hosts[0],
    id: `host-${index + 1}`,
    label: `Host ${index + 1}`,
  }));
  const remote: SyncPayload = {
    ...baseline,
    hosts: baseline.hosts.slice(0, 1),
    syncedAt: NOW + 1,
  };
  const plan = planConvergentSyncMigration({
    localPayload: emptyPayload(),
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: remote,
      trustedBaseline: baseline,
    }],
    deviceId: 'fresh-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, false);
  assert.equal(plan.preview.shrinkFindings[0]?.provider, 'github');
  assert.equal(plan.preview.shrinkFindings[0]?.finding.lost, 3);
  assert.match(plan.preview.blockedReasons.join(' '), /remove too many entities/);
});

test('migration blocks unresolved v1 conflicts and future provider schemas', () => {
  const baseline = payload('Base');
  const conflict = planConvergentSyncMigration({
    localPayload: payload('Local'),
    localTrustedBaseline: baseline,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta(),
      payload: payload('Remote'),
      trustedBaseline: baseline,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });
  assert.equal(conflict.preview.canInitialize, false);
  assert.match(conflict.preview.blockedReasons.join(' '), /unresolved conflicts/);

  const future = planConvergentSyncMigration({
    localPayload: baseline,
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: { ...meta(), syncSchemaVersion: 3 } as unknown as SyncFileMeta,
      payload: baseline,
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });
  assert.equal(future.preview.canInitialize, false);
  assert.equal(future.preview.providers[0].schemaVersion, 'future');
});

test('migration retains conflict-only state and refreshes after each local resolution', () => {
  const baseline = payload();
  const base = createConvergentSyncStateFromPayload(baseline, 'seed', NOW);
  const leftPayload = payload('Left');
  leftPayload.hosts[0].hostname = 'left.example.com';
  const rightPayload = payload('Right');
  rightPayload.hosts[0].hostname = 'right.example.com';
  const state = mergeConvergentSyncStates(
    applyLegacySyncPayload(base, baseline, leftPayload, 'left', NOW + 1),
    applyLegacySyncPayload(base, baseline, rightPayload, 'right', NOW + 2),
  );
  const remote = withConvergentSyncEnvelope(state, {
    syncedAt: NOW + 3,
    pluginSidecars: { version: 1, entries: [] },
    aiSessions: [{
      id: 'chat', title: 'Chat', agentId: 'catty', scope: { type: 'global' },
      createdAt: NOW, updatedAt: NOW, messages: [],
    }],
  });
  const options = {
    localPayload: emptyPayload(),
    localTrustedBaseline: null,
    providers: [{
      provider: 'github' as const,
      status: 'ready' as const,
      meta: meta({ syncSchemaVersion: 2 }),
      payload: remote,
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 4,
  };
  let plan = planConvergentSyncMigration(options);
  const originalPlan = plan;
  assert.equal(plan.preview.canInitialize, false);
  assert.equal(plan.preview.conflictCount, 2);
  assert.deepEqual(plan.preview.blockedReasons, ['The convergent state contains unresolved field conflicts']);
  assert.ok(plan.state);
  assert.equal(plan.payload, null);

  for (const remaining of [1, 0]) {
    const conflict = plan.preview.conflicts[0];
    const candidate = conflict.candidates.find((entry) => entry.dot.deviceId === 'left')!;
    const resolved = resolveConvergentFieldConflict(
      plan.state!, conflict, dotKey(candidate.dot), 'local-device', NOW + 5,
    );
    plan = refreshConvergentSyncMigrationPlan(plan, resolved);
    assert.equal(plan.preview.conflictCount, remaining);
    assert.equal(plan.preview.conflicts.length, remaining);
    assert.equal(plan.preview.canInitialize, remaining === 0);
    assert.equal(plan.preview.blockedReasons.length, remaining === 0 ? 0 : 1);
    assert.equal(plan.payload === null, remaining > 0);
  }
  assert.equal(originalPlan.preview.conflictCount, 2);
  assert.equal(plan.payload?.hosts[0].label, 'Left');
  assert.equal(plan.payload?.hosts[0].hostname, 'left.example.com');
  assert.equal(plan.payload?.convergentSync?.schemaVersion, 2);
  assert.deepEqual(plan.payload?.pluginSidecars, remote.pluginSidecars);
  assert.deepEqual(plan.payload?.aiSessions, remote.aiSessions);
  assert.deepEqual(plan.preview.providers, originalPlan.preview.providers);
  assert.deepEqual(plan.preview.entityCounts, originalPlan.preview.entityCounts);

  // A field picker must never make a separate migration blocker resolvable.
  const blocked = planConvergentSyncMigration({ ...options, localPayload: payload('Unbased local edit') });
  assert.ok(blocked.preview.conflictCount > 0);
  assert.match(blocked.preview.blockedReasons.join('; '), /no trusted legacy baseline/);
  assert.equal(blocked.state, null);
  assert.equal(blocked.materializedPayload, null);
  assert.equal(blocked.payload, null);
  assert.throws(() => refreshConvergentSyncMigrationPlan(blocked, state), /No resolvable/);

  const unavailable = planConvergentSyncMigration({
    ...options,
    providers: [...options.providers, { provider: 'google', status: 'unavailable', message: 'offline' }],
  });
  assert.equal(unavailable.preview.canInitialize, false);
  assert.equal(unavailable.state, null);
  assert.equal(unavailable.payload, null);
});

test('joining existing v2 data blocks changed legacy writers without a trusted baseline', () => {
  const remoteState = createConvergentSyncStateFromPayload(payload('Remote'), 'remote', NOW);
  const remotePayload = withConvergentSyncEnvelope(remoteState, { syncedAt: NOW });
  const plan = planConvergentSyncMigration({
    localPayload: payload('Unbased local edit'),
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta({ syncSchemaVersion: 2 }),
      payload: remotePayload,
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, false);
  assert.match(plan.preview.blockedReasons.join(' '), /no trusted legacy baseline/);
  assert.equal(plan.state, null);
});

test('joining existing v2 data blocks a shrunk legacy local source', () => {
  const baseline = payload('Remote');
  baseline.hosts = Array.from({ length: 4 }, (_, index) => ({
    ...baseline.hosts[0],
    id: `host-${index + 1}`,
    label: `Host ${index + 1}`,
  }));
  const local: SyncPayload = {
    ...baseline,
    hosts: baseline.hosts.slice(0, 1),
    syncedAt: NOW + 1,
  };
  const remoteState = createConvergentSyncStateFromPayload(baseline, 'remote', NOW);
  const plan = planConvergentSyncMigration({
    localPayload: local,
    localTrustedBaseline: baseline,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta({ syncSchemaVersion: 2 }),
      payload: withConvergentSyncEnvelope(remoteState, { syncedAt: NOW }),
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, false);
  assert.match(plan.preview.blockedReasons.join(' '), /legacy-local:local-device.*remove too many entities/);
  assert.equal(plan.state, null);
});

test('joining existing v2 data blocks a shrunk legacy provider source', () => {
  const baseline = payload('Remote');
  baseline.hosts = Array.from({ length: 4 }, (_, index) => ({
    ...baseline.hosts[0],
    id: `host-${index + 1}`,
    label: `Host ${index + 1}`,
  }));
  const legacy: SyncPayload = {
    ...baseline,
    hosts: baseline.hosts.slice(0, 1),
    syncedAt: NOW + 1,
  };
  const remoteState = createConvergentSyncStateFromPayload(baseline, 'remote', NOW);
  const plan = planConvergentSyncMigration({
    localPayload: emptyPayload(),
    localTrustedBaseline: null,
    providers: [
      {
        provider: 'github',
        status: 'ready',
        meta: meta({ syncSchemaVersion: 2 }),
        payload: withConvergentSyncEnvelope(remoteState, { syncedAt: NOW }),
        trustedBaseline: null,
      },
      {
        provider: 'webdav',
        status: 'ready',
        meta: meta({ deviceId: 'legacy-device' }),
        payload: legacy,
        trustedBaseline: baseline,
      },
    ],
    deviceId: 'fresh-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, false);
  assert.equal(plan.preview.shrinkFindings[0]?.provider, 'webdav');
  assert.equal(plan.preview.shrinkFindings[0]?.finding.lost, 3);
});

test('v2 migration shrink checks preserve optional collections omitted by legacy clients', () => {
  const baseline = payload('Remote');
  baseline.identities = Array.from({ length: 4 }, (_, index) => ({
    id: `identity-${index + 1}`,
    label: `Identity ${index + 1}`,
    username: `user-${index + 1}`,
    authMethod: 'password' as const,
    created: NOW,
  }));
  const local = {
    ...baseline,
    identities: undefined,
    syncedAt: NOW + 1,
  } as unknown as SyncPayload;
  const remoteState = createConvergentSyncStateFromPayload(baseline, 'remote', NOW);
  const plan = planConvergentSyncMigration({
    localPayload: local,
    localTrustedBaseline: baseline,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta({ syncSchemaVersion: 2 }),
      payload: withConvergentSyncEnvelope(remoteState, { syncedAt: NOW }),
      trustedBaseline: null,
    }],
    deviceId: 'local-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.equal(plan.preview.shrinkFindings.length, 0);
  assert.equal(plan.payload?.identities?.length, 4);
});

test('a fresh entity-empty device adopts existing v2 data without a trusted baseline', () => {
  const remoteState = createConvergentSyncStateFromPayload(payload('Remote'), 'remote', NOW);
  const remotePayload = withConvergentSyncEnvelope(remoteState, { syncedAt: NOW });
  const plan = planConvergentSyncMigration({
    localPayload: emptyPayload({ theme: 'light' }),
    localTrustedBaseline: null,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta({ syncSchemaVersion: 2 }),
      payload: remotePayload,
      trustedBaseline: null,
    }],
    deviceId: 'fresh-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.equal(plan.payload?.hosts[0].label, 'Remote');
  assert.equal(plan.payload?.settings?.theme, 'dark');
});

test('an empty local snapshot with a trusted baseline remains a real deletion', () => {
  const baseline = payload('Remote');
  const remoteState = createConvergentSyncStateFromPayload(baseline, 'remote', NOW);
  const remotePayload = withConvergentSyncEnvelope(remoteState, { syncedAt: NOW });
  const plan = planConvergentSyncMigration({
    localPayload: emptyPayload(),
    localTrustedBaseline: baseline,
    providers: [{
      provider: 'github',
      status: 'ready',
      meta: meta({ syncSchemaVersion: 2 }),
      payload: remotePayload,
      trustedBaseline: null,
    }],
    deviceId: 'legacy-device',
    now: NOW + 1,
  });

  assert.equal(plan.preview.canInitialize, true);
  assert.deepEqual(plan.payload?.hosts, []);
});
