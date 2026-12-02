import assert from 'node:assert/strict';
import test from 'node:test';

import type { AISession } from '../infrastructure/ai/types.ts';
import {
  DEFAULT_AI_SESSION_STORAGE_BUDGET_MB,
  DEFAULT_MAX_STORED_SESSIONS,
  EXPANDED_MAX_STORED_SESSIONS,
  MAX_AI_SESSION_STORAGE_BUDGET_MB,
  MIN_AI_SESSION_STORAGE_BUDGET_MB,
  enforceAiSessionStorageBudget,
  normalizeAiSessionStorageBudgetMb,
  resolveMaxStoredSessionsForBudget,
} from './aiSessionStorageBudget.ts';

function makeSession(id: string, updatedAt: number): AISession {
  return {
    id,
    title: id,
    agentId: 'catty',
    scope: { type: 'global' },
    messages: [],
    createdAt: updatedAt,
    updatedAt,
  };
}

test('normalizeAiSessionStorageBudgetMb clamps finite values and preserves 0 as unlimited', () => {
  assert.equal(normalizeAiSessionStorageBudgetMb(undefined), DEFAULT_AI_SESSION_STORAGE_BUDGET_MB);
  assert.equal(normalizeAiSessionStorageBudgetMb(Number.NaN), DEFAULT_AI_SESSION_STORAGE_BUDGET_MB);
  assert.equal(normalizeAiSessionStorageBudgetMb(0), 0);
  assert.equal(normalizeAiSessionStorageBudgetMb(-5), 0);
  assert.equal(normalizeAiSessionStorageBudgetMb(5), MIN_AI_SESSION_STORAGE_BUDGET_MB);
  assert.equal(normalizeAiSessionStorageBudgetMb(500), 500);
  assert.equal(normalizeAiSessionStorageBudgetMb(99999), MAX_AI_SESSION_STORAGE_BUDGET_MB);
});

test('resolveMaxStoredSessionsForBudget expands session count cap above 200 MB or when unlimited', () => {
  assert.equal(resolveMaxStoredSessionsForBudget(50), DEFAULT_MAX_STORED_SESSIONS);
  assert.equal(resolveMaxStoredSessionsForBudget(200), DEFAULT_MAX_STORED_SESSIONS);
  assert.equal(resolveMaxStoredSessionsForBudget(500), EXPANDED_MAX_STORED_SESSIONS);
  assert.equal(resolveMaxStoredSessionsForBudget(0), EXPANDED_MAX_STORED_SESSIONS);
});

test('enforceAiSessionStorageBudget evicts oldest and largest sessions down to 85% watermark while protecting newest', () => {
  const MB = 1024 * 1024;
  const sessions = [
    makeSession('old-giant', 1000),
    makeSession('old-small', 1500),
    makeSession('mid-large', 5000),
    makeSession('newest-large', 10000),
  ];
  const sizes: Record<string, number> = {
    'old-giant': 12 * MB,
    'old-small': 1 * MB,
    'mid-large': 8 * MB,
    'newest-large': 10 * MB,
  };

  // Total = 31 MB, budget = 20 MB, target watermark = 17 MB.
  // Evicting old-giant (12 MB) leaves 19 MB (> 17 MB), then mid-large (8 MB) leaves 11 MB (<= 17 MB).
  const result = enforceAiSessionStorageBudget(sessions, 20, {
    estimateBytes: (s) => sizes[s.id] ?? 0,
  });

  assert.deepEqual(
    result.evicted.map((s) => s.id),
    ['old-giant', 'mid-large'],
  );
  assert.deepEqual(
    result.retained.map((s) => s.id),
    ['old-small', 'newest-large'],
  );
  assert.equal(result.totalBytesBefore, 31 * MB);
  assert.equal(result.totalBytesAfter, 11 * MB);
});

test('enforceAiSessionStorageBudget never evicts when budget is 0 (unlimited)', () => {
  const MB = 1024 * 1024;
  const sessions = [makeSession('a', 1), makeSession('b', 2)];
  const result = enforceAiSessionStorageBudget(sessions, 0, {
    estimateBytes: () => 500 * MB,
  });
  assert.equal(result.evicted.length, 0);
  assert.equal(result.retained.length, 2);
});
