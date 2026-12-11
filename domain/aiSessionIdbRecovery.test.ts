import assert from 'node:assert/strict';
import test from 'node:test';
import {
  beginPendingSessionRead,
  clearPendingSessionRead,
  EMPTY_AI_SESSIONS_IDB_RECOVERY_STATE,
  isRecoveryStateEmpty,
  normalizeAiSessionsIdbRecoveryState,
  promotePendingReadToQuarantine,
  pruneQuarantinedSessionIds,
  quarantineSessionId,
  removeQuarantinedSessionIds,
} from './aiSessionIdbRecovery';

test('normalizeAiSessionsIdbRecoveryState sanitizes malformed inputs and deduplicates quarantined IDs', () => {
  assert.deepEqual(normalizeAiSessionsIdbRecoveryState(null), { pendingReadId: null, quarantinedIds: [] });
  assert.deepEqual(normalizeAiSessionsIdbRecoveryState('bad'), { pendingReadId: null, quarantinedIds: [] });
  assert.deepEqual(
    normalizeAiSessionsIdbRecoveryState({
      pendingReadId: '',
      quarantinedIds: ['a', '', 123, 'b', 'a', null],
    }),
    { pendingReadId: null, quarantinedIds: ['a', 'b'] },
  );
  assert.deepEqual(
    normalizeAiSessionsIdbRecoveryState({
      pendingReadId: 'crash-1',
      quarantinedIds: ['old-1'],
    }),
    { pendingReadId: 'crash-1', quarantinedIds: ['old-1'] },
  );
});

test('crash-breadcrumb transitions promote incomplete pendingReadId and preserve idempotence', () => {
  let state = EMPTY_AI_SESSIONS_IDB_RECOVERY_STATE;
  assert.equal(isRecoveryStateEmpty(state), true);

  state = beginPendingSessionRead(state, 'huge-1');
  assert.deepEqual(state, { pendingReadId: 'huge-1', quarantinedIds: [] });
  assert.equal(isRecoveryStateEmpty(state), false);

  // Simulate reboot after crash while pendingReadId was still set
  const promoted = promotePendingReadToQuarantine(state);
  assert.equal(promoted.promotedId, 'huge-1');
  assert.deepEqual(promoted.state, { pendingReadId: null, quarantinedIds: ['huge-1'] });

  // Promoting again is a no-op
  const promotedAgain = promotePendingReadToQuarantine(promoted.state);
  assert.equal(promotedAgain.promotedId, null);
  assert.equal(promotedAgain.state, promoted.state);

  // Normal read begin + clear leaves quarantinedIds intact
  const reading = beginPendingSessionRead(promoted.state, 'healthy-1');
  assert.deepEqual(reading, { pendingReadId: 'healthy-1', quarantinedIds: ['huge-1'] });
  const cleared = clearPendingSessionRead(reading, 'healthy-1');
  assert.deepEqual(cleared, { pendingReadId: null, quarantinedIds: ['huge-1'] });

  // JS error quarantine adds ID and clears matching pendingReadId
  const failing = beginPendingSessionRead(cleared, 'corrupt-2');
  const quarantined = quarantineSessionId(failing, 'corrupt-2');
  assert.deepEqual(quarantined, { pendingReadId: null, quarantinedIds: ['huge-1', 'corrupt-2'] });

  // Pruning removes IDs no longer present in IndexedDB
  const pruned = pruneQuarantinedSessionIds(quarantined, new Set(['corrupt-2', 'healthy-1']));
  assert.deepEqual(pruned, { pendingReadId: null, quarantinedIds: ['corrupt-2'] });

  // Explicit removal clears the remaining ID
  const removed = removeQuarantinedSessionIds(pruned, ['corrupt-2']);
  assert.deepEqual(removed, { pendingReadId: null, quarantinedIds: [] });
  assert.equal(isRecoveryStateEmpty(removed), true);
});
