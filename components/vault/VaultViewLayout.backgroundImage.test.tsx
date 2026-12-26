import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

const source = readFileSync(new URL('./VaultViewLayout.tsx', import.meta.url), 'utf8');

test('Vaults renders the background image inside the main content surface', () => {
  assert.match(source, /useTerminalBackgroundImage\(\)/);
  assert.match(
    source,
    /isTerminalBackgroundImageActiveFor\(\s*vaultBackgroundImage,\s*"vaults",?\s*\)/,
  );
  assert.match(source, /className="relative isolate flex min-h-0 min-w-0 flex-1 overflow-hidden rounded-xl/);

  const surfaceIndex = source.indexOf('data-section="vault-surface"');
  const backgroundIndex = source.indexOf('<BackgroundImageLayer');
  const mainIndex = source.indexOf('data-section="vault-main"');
  assert.ok(surfaceIndex >= 0 && backgroundIndex > surfaceIndex);
  assert.ok(mainIndex > backgroundIndex, 'background layer must render behind vault-main');
  assert.match(source, /<BackgroundImageLayer[\s\S]*?className="-z-10"/);
});
