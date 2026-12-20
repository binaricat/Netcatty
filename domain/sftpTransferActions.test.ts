import assert from 'node:assert/strict';
import test from 'node:test';
import type { TransferTask } from './models';
import {
  getGlobalTransferBatchEligibility,
  isTransferTaskPausable,
  isTransferTaskResumable,
  listGloballyPausableTransferIds,
  listGloballyResumableTransferIds,
} from './sftpTransferActions';

test('a partially failed folder pause can be retried or explicitly resumed', () => {
  const task = { id: 'folder', status: 'pausing', isDirectory: true, resumable: true,
    pauseUnavailableReason: 'This transfer cannot be paused yet' } as TransferTask;
  assert.equal(getGlobalTransferBatchEligibility([task]).pausableCount, 1);
  assert.equal(getGlobalTransferBatchEligibility([task]).resumableCount, 1);
  assert.deepEqual(listGloballyPausableTransferIds([task]), ['folder']);
  assert.equal(getGlobalTransferBatchEligibility([{ ...task, pauseUnavailableReason: undefined }]).pausableCount, 0);
});

test('bulk pause/resume eligibility matches per-row pausable/resumable predicates for queued and reconnecting tasks (#3570)', () => {
  const queued = { id: 'q1', status: 'queued', resumable: true } as TransferTask;
  const pending = { id: 'p1', status: 'pending', resumable: true } as TransferTask;
  const reconnecting = { id: 'r1', status: 'pending', resumable: true, reconnectRequired: true } as TransferTask;
  const draining = { id: 'd1', status: 'pausing', resumable: true } as TransferTask;
  const paused = { id: 'pa1', status: 'paused', resumable: true } as TransferTask;
  const tasks = [queued, pending, reconnecting, draining, paused];

  assert.equal(isTransferTaskPausable(queued), true);
  assert.equal(isTransferTaskPausable(pending), true);
  assert.equal(isTransferTaskPausable(reconnecting), false);
  assert.equal(isTransferTaskPausable(draining), false);
  assert.equal(isTransferTaskResumable(draining), false);
  assert.equal(isTransferTaskResumable(paused), true);

  assert.deepEqual(listGloballyPausableTransferIds(tasks), ['q1', 'p1']);
  assert.deepEqual(listGloballyResumableTransferIds(tasks), ['pa1']);
  assert.deepEqual(getGlobalTransferBatchEligibility(tasks), {
    cancellableCount: 5,
    pausableCount: 2,
    resumableCount: 1,
  });
});
