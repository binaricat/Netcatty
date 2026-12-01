import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

const read = (relative: string): string =>
  readFileSync(new URL(relative, import.meta.url), 'utf8');

test('manual per-provider sync narrows convergent sync to the selected provider while staying on the convergent writer', () => {
  // 1. The implementation keeps the convergent writer when initialized (preserving
  //    the pause guard) and narrows the run with targetProviders: [provider].
  const impl = read('./providerSyncMethods.ts');
  const syncToProviderStart = impl.indexOf('export async function syncToProviderImpl');
  const syncToProviderEnd = impl.indexOf('export async function downloadFromProviderImpl');
  assert.ok(syncToProviderStart >= 0 && syncToProviderEnd > syncToProviderStart, 'syncToProviderImpl slice must exist');
  const syncToProviderSlice = impl.slice(syncToProviderStart, syncToProviderEnd);

  assert.match(
    syncToProviderSlice,
    /forceSingleProvider\?:\s*boolean;/,
    'syncToProviderImpl must accept forceSingleProvider',
  );
  assert.match(
    syncToProviderSlice,
    /if\s*\(\s*convergentConfig\.initialized\s*\)/,
    'syncToProviderImpl must stay on the convergent writer whenever convergent sync is initialized',
  );
  assert.doesNotMatch(
    syncToProviderSlice,
    /convergentConfig\.initialized\s*&&\s*!opts\.forceSingleProvider/,
    'forceSingleProvider must not skip the convergent writer or pause guard',
  );
  assert.match(
    syncToProviderSlice,
    /syncAllProvidersConvergentlyImpl\.call\([\s\S]*?opts\.forceSingleProvider\s*\?\s*\{\s*targetProviders:\s*\[\s*provider\s*\]\s*\}\s*:\s*\{\s*\}/,
    'syncToProviderImpl must narrow convergent sync with targetProviders: [provider] when forceSingleProvider is set',
  );

  // 2. The manager passes the flag through on syncToProvider; syncAllProviders stays all-providers.
  const manager = read('../CloudSyncManager.ts');
  const managerSyncToStart = manager.indexOf('async syncToProvider(');
  const managerSyncToEnd = manager.indexOf('async downloadFromProvider(');
  assert.ok(managerSyncToStart >= 0 && managerSyncToEnd > managerSyncToStart, 'CloudSyncManager.syncToProvider slice must exist');
  const managerSlice = manager.slice(managerSyncToStart, managerSyncToEnd);
  assert.match(
    managerSlice,
    /forceSingleProvider\?:\s*boolean;/,
    'CloudSyncManager.syncToProvider must forward forceSingleProvider',
  );

  const managerSyncAllStart = manager.indexOf('async syncAllProviders(');
  const managerSyncAllEnd = manager.indexOf('setDeviceName(');
  assert.ok(managerSyncAllStart >= 0 && managerSyncAllEnd > managerSyncAllStart, 'CloudSyncManager.syncAllProviders slice must exist');
  const managerSyncAllSlice = manager.slice(managerSyncAllStart, managerSyncAllEnd);
  assert.doesNotMatch(
    managerSyncAllSlice,
    /forceSingleProvider|targetProviders/,
    'CloudSyncManager.syncAllProviders must stay all-providers',
  );

  // 3. The hook exposes the flag on syncToProvider while syncNow stays all-providers.
  const hook = read('../../../application/state/useCloudSync.ts');
  assert.match(
    hook,
    /interface CloudSyncRunOptions[\s\S]*?forceSingleProvider\?:\s*boolean;/,
    'useCloudSync CloudSyncRunOptions must declare forceSingleProvider',
  );
  assert.match(
    hook,
    /'overrideShrink' \| 'applyConvergentPayload' \| 'signal' \| 'forceSingleProvider'/,
    'useCloudSync.syncToProvider must expose forceSingleProvider',
  );
  const syncNowStart = hook.indexOf('const syncNowWithUnlock =');
  const syncNowEnd = hook.indexOf('const syncToProviderWithUnlock =');
  assert.ok(syncNowStart >= 0 && syncNowEnd > syncNowStart, 'useCloudSync.syncNowWithUnlock slice must exist');
  const syncNowSlice = hook.slice(syncNowStart, syncNowEnd);
  assert.doesNotMatch(
    syncNowSlice,
    /forceSingleProvider|targetProviders/,
    'useCloudSync.syncNow must stay all-providers',
  );

  // 4. The UI's per-provider Sync button narrows with forceSingleProvider: true;
  //    syncNow call sites stay all-providers.
  const settings = read('../../../components/CloudSyncSettings.tsx');
  const handleSyncStart = settings.indexOf('const handleSync = async');
  const handleSyncEnd = settings.indexOf('const handleResolveConflict = async');
  assert.ok(handleSyncStart >= 0 && handleSyncEnd > handleSyncStart, 'CloudSyncSettings.handleSync slice must exist');
  const handleSyncSlice = settings.slice(handleSyncStart, handleSyncEnd);
  assert.match(
    handleSyncSlice,
    /sync\.syncToProvider\(provider, payload,/,
    'CloudSyncSettings.handleSync must call sync.syncToProvider',
  );
  assert.match(
    handleSyncSlice,
    /forceSingleProvider:\s*true/,
    'CloudSyncSettings per-provider Sync button must narrow convergent sync with forceSingleProvider: true',
  );

  const settingsSyncNowStart = settings.indexOf('sync.syncNow(');
  const settingsSyncNowEnd = settings.indexOf('});', settingsSyncNowStart);
  assert.ok(settingsSyncNowStart >= 0 && settingsSyncNowEnd > settingsSyncNowStart, 'CloudSyncSettings sync.syncNow call must exist');
  const settingsSyncNowSlice = settings.slice(settingsSyncNowStart, settingsSyncNowEnd);
  assert.doesNotMatch(
    settingsSyncNowSlice,
    /forceSingleProvider|targetProviders/,
    'CloudSyncSettings sync.syncNow call must stay all-providers',
  );
});
