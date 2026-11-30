import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const topTabsSource = readFileSync(new URL('./TopTabs.tsx', import.meta.url), 'utf8');
const indexCss = readFileSync(new URL('../index.css', import.meta.url), 'utf8');

test('Windows top tabs are clickable at the top edge and the drag stripe is absent', () => {
  assert.match(topTabsSource, /data-section="top-tabs-toolbar-row"/);
  assert.doesNotMatch(topTabsSource, /absolute inset-x-0 top-0 h-1 app-drag pointer-events-auto z-10/);
  assert.match(
    indexCss,
    /html\.platform-win32\s+\[data-section="top-tabs-toolbar-row"\]\s*\{\s*height:\s*1\.75rem;/,
  );
});
