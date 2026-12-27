import assert from 'node:assert/strict';
import test from 'node:test';
import { ToolResultDedup } from './toolResultDedup';

test('completed write replay is ordered, one-shot, and scoped to the current turn', () => {
  const dedup = new ToolResultDedup();
  dedup.beginTurn();
  dedup.rememberCompletedWrite('same-command', 'a', 'first');
  dedup.rememberCompletedWrite('same-command', 'b', 'second');
  dedup.enableWriteReplay();

  assert.equal(dedup.replayCompletedWrite('same-command'), 'first');
  assert.equal(dedup.replayCompletedWrite('same-command'), 'second');
  assert.equal(dedup.replayCompletedWrite('same-command'), undefined);

  dedup.rememberCompletedWrite('later-command', 'c', 'later');
  assert.equal(dedup.replayCompletedWrite('later-command'), undefined);

  dedup.beginTurn();
  dedup.enableWriteReplay();
  assert.equal(dedup.replayCompletedWrite('same-command'), undefined);
  assert.equal(dedup.replayCompletedWrite('later-command'), undefined);
});

test('completed writes already present in retry history are not replayed', () => {
  const dedup = new ToolResultDedup();
  dedup.beginTurn();
  dedup.rememberCompletedWrite('preserved-command', 'a', 'old result');
  dedup.enableWriteReplay([{ fingerprint: 'preserved-command', toolCallId: 'a' }]);

  assert.equal(dedup.replayCompletedWrite('preserved-command'), undefined);
});

test('remainingBudget and refundBudget charge only actual usage and reset per turn (#4832)', () => {
  const dedup = new ToolResultDedup();
  dedup.beginTurn();

  assert.equal(dedup.remainingBudget('read', 4_000), 4_000);
  const granted = dedup.takeBudget('read', 2_000, 4_000);
  assert.equal(granted, 2_000);
  assert.equal(dedup.remainingBudget('read', 4_000), 2_000);

  dedup.refundBudget('read', granted - 35);
  assert.equal(dedup.remainingBudget('read', 4_000), 3_965);

  dedup.refundBudget('read', 35);
  assert.equal(dedup.remainingBudget('read', 4_000), 4_000);

  dedup.takeBudget('read', 4_000, 4_000);
  assert.equal(dedup.remainingBudget('read', 4_000), 0);
  dedup.beginTurn();
  assert.equal(dedup.remainingBudget('read', 4_000), 4_000);
});
