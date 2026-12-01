import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

const read = (relative: string): string =>
  readFileSync(new URL(relative, import.meta.url), 'utf8');

test('manual per-provider sync bypasses convergent fan-out while syncAll stays intact', () => {
  // 1. The implementation gates the convergent branch on the one-shot flag.
  const impl = read('./providerSyncMethods.ts');
  assert.match(
    impl,
    /forceSingleProvider\?: boolean;/,
    'syncToProviderImpl must accept forceSingleProvider',
  );
  assert.match(
    impl,
    /convergentConfig\.initialized\s*&&\s*!opts\.forceSingleProvider/,
    'convergent fan-out must be skipped when forceSingleProvider is set',
  );

  // 2. The manager passes the flag through unchanged.
  const manager = read('../CloudSyncManager.ts');
  const managerSlice = manager.slice(
    manager.indexOf('async syncToProvider('),
    manager.indexOf('async downloadFromProvider('),
  );
  assert.match(managerSlice, /forceSingleProvider\?: boolean;/);

  // 3. The hook exposes the flag on syncToProvider.
  const hook = read('../../../application/state/useCloudSync.ts');
  assert.match(hook, /interface CloudSyncRunOptions[\s\S]*?forceSingleProvider\?: boolean;/);
  assert.match(hook, /'overrideShrink' \| 'applyConvergentPayload' \| 'signal' \| 'forceSingleProvider'/);

  // 4. The UI's per-provider button passes it; syncAll (top bar) is untouched.
  const settings = read('../../../components/CloudSyncSettings.tsx');
  const handleSyncSlice = settings.slice(
    settings.indexOf('const handleSync = async'),
    settings.indexOf('const handleOpenHistory'),
  );
  assert.match(handleSyncSlice, /sync\.syncToProvider\(provider, payload,/);
  assert.match(handleSyncSlice, /forceSingleProvider:\s*true/);
});
