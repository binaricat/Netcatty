import assert from 'node:assert/strict';
import test from 'node:test';

import { STORAGE_KEY_VAULT_APPLY_IN_PROGRESS } from '../../config/storageKeys.ts';
import { CloudSyncManager } from '../CloudSyncManager.ts';
import type { SyncPayload } from '../../../domain/sync.ts';

test('manual and convergent sync writes refuse to use an interrupted Vault', async (t) => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, 'localStorage', previous);
    else Reflect.deleteProperty(globalThis, 'localStorage');
  });
  const partial: SyncPayload = { hosts: [], keys: [], snippets: [], customGroups: [], syncedAt: 1 };
  let marker: string | null = null;
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: { getItem: (key: string) => key === STORAGE_KEY_VAULT_APPLY_IN_PROGRESS ? marker : null },
  });

  // The broken mock proves none of these operations reaches the provider or
  // starts applying a remote payload while local recovery is pending.
  const absentManager = Object.create(null) as CloudSyncManager;
  const methods = CloudSyncManager.prototype;
  const apply = async () => { assert.fail('should not apply while recovery is pending'); };
  const writes = [
    () => methods.syncToProvider.call(absentManager, 'webdav', partial, { forceSingleProvider: true }),
    () => methods.syncAllProviders.call(absentManager, partial, { conflictActionOverride: 'upload-local' }),
    () => methods.resolveConvergentConflict.call(absentManager, 'host', 'revision', apply),
    () => methods.downgradeConvergentSync.call(absentManager, true, () => partial, apply),
    () => methods.syncConvergentProvidersUnderLock.call(absentManager, partial, apply),
  ];
  for (const storedMarker of ['{"startedAt":1,"protectiveBackupId":"pre-apply"}', '{']) {
    marker = storedMarker;
    for (const write of writes) {
      await assert.rejects(async () => { await write(); }, /interrupted Vault apply/i);
    }
  }
});
