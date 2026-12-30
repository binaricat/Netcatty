// Run via Node + tsx from the Electron checkout, against disposable values only.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
const load = (file) => import(pathToFileURL(resolve(file)).href);
const { EncryptionService } = await load("infrastructure/services/EncryptionService.ts");
const { mergeSyncPayloads } = await load("domain/syncMerge.ts");
const crdt = await load("domain/convergentSync/index.ts");
const { base, left, right, files } = JSON.parse(readFileSync(0, "utf8"));
const password = "fixture-cloud-only";
const source = crdt.createConvergentSyncStateFromPayload(base, "source", 100);
const state = crdt.mergeConvergentSyncStates(
  crdt.applyLegacySyncPayload(source, base, left, "left", 200),
  crdt.applyLegacySyncPayload(source, base, right, "right", 300),
);
const ordinary = mergeSyncPayloads(base, left, right).payload;
const multi = crdt.withConvergentSyncEnvelope(state, { syncedAt: 400 });
const results = [];
for (const [index, expected] of [ordinary, multi].entries()) {
  const outgoing = await EncryptionService.encryptPayload(
    expected, password, "electron", "fixture", "test",
  );
  assert.equal(files[index].meta.syncSchemaVersion, index === 0 ? undefined : 2);
  const received = await EncryptionService.decryptPayload(files[index], password);
  assert.deepEqual(received.settings, expected.settings);
  assert.equal(received.hosts[0].password, expected.hosts[0].password);
  assert.equal(received.hosts[0].label, expected.hosts[0].label);
  assert.equal(received.keys[0].privateKey, expected.keys[0].privateKey);
  assert.deepEqual(received.customGroups, expected.customGroups);
  if (index) {
    assert.equal(
      crdt.serializeConvergentSyncState(crdt.validateConvergentSyncPayload(files[index].meta, received)),
      crdt.serializeConvergentSyncState(state),
    );
  }
  results.push(outgoing);
}
process.stdout.write(JSON.stringify(results));
