import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

// A layout-only split retargets the panel to another terminal scope without
// remounting it, so the local composer buffer must not cross scopes.
const source = readFileSync(new URL('./AIChatSidePanel.tsx', import.meta.url), 'utf8');

function scopeFlushCleanup(): string {
  const end = source.indexOf('}, [flushDraftText, scopeKey]);');
  assert.ok(end > 0, 'scope flush cleanup effect must exist');
  const start = source.lastIndexOf('useEffect(() => () => {', end);
  assert.ok(start > 0, 'cleanup effect start must exist');
  return source.slice(start, end);
}

test('scope retarget drops the local composer buffer after flushing it to the previous scope', () => {
  const cleanup = scopeFlushCleanup();
  // Flush first (the old closure persists into the previous scope), then drop.
  const flushIndex = cleanup.indexOf('flushDraftText();');
  const clearIndex = cleanup.indexOf('pendingComposerTextRef.current = null;');
  assert.ok(flushIndex >= 0, 'cleanup must flush the pending text');
  assert.ok(clearIndex > flushIndex, 'buffer must be cleared after the flush');
  // Only on an actual scope change, so text typed during a send survives.
  assert.match(cleanup, /latestScopeKeyRef\.current !== scopeKey/);
  // The reconciled draft snapshot must be dropped as well.
  assert.match(cleanup, /currentDraftRef\.current = null;/);
});

test('live scope ref tracks the current scope on every render', () => {
  assert.match(
    source,
    /const latestScopeKeyRef = useRef\(scopeKey\);\s*\n\s*latestScopeKeyRef\.current = scopeKey;/,
  );
});
