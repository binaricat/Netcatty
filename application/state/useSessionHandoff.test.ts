import assert from 'node:assert/strict';
import test from 'node:test';
import { runSessionHandoff } from './useSessionHandoff';
import type { AIDraft, AISession, AISessionHandoffSummary } from '../../infrastructure/ai/types';

function makeSession(): AISession {
  return {
    id: 'ai_1',
    title: 'Debug S3 sync',
    agentId: 'codex',
    scope: { type: 'workspace', targetId: 'ws-1', hostIds: ['host-1'] },
    messages: [
      { id: 'm1', role: 'user', content: 'Check S3 sync logs', timestamp: 1_000 },
      { id: 'm2', role: 'assistant', content: 'Verified S3 shard upload.', timestamp: 2_000 },
    ],
    createdAt: 1_000,
    updatedAt: 2_000,
  };
}

test('runSessionHandoff aborts note linking when updateNotes returns false', async () => {
  const persistedSummaries: Array<{ sessionId: string; summary: AISessionHandoffSummary }> = [];
  const appliedDrafts: AIDraft[] = [];

  const outcome = await runSessionHandoff({
    session: makeSession(),
    mode: 'save-note',
    currentAgentId: 'codex',
    effectiveActiveModelId: '',
    providers: [],
    getComposerText: () => '',
    isStillOnSourceSession: () => true,
    updateSessionHandoffSummary: (sessionId, summary) => {
      persistedSummaries.push({ sessionId, summary });
    },
    applyHandoffDraft: (draft) => appliedDrafts.push(draft),
    generateSummaryImpl: async () => ({ content: '### Goal\nSummary', source: 'local' }),
    getNotesActionsImpl: () => ({
      updateNotes: () => false,
      updateNoteGroups: () => {},
    }),
    getNotesSnapshotImpl: () => ({ notes: [], noteGroups: [] }),
  });

  assert.deepEqual(outcome, { status: 'note-write-failed' });
  assert.equal(persistedSummaries.length, 0);
  assert.equal(appliedDrafts.length, 0);
});

test('runSessionHandoff preserves concurrent composer edits while still persisting source summary', async () => {
  const persistedSummaries: Array<{ sessionId: string; summary: AISessionHandoffSummary }> = [];
  const appliedDrafts: AIDraft[] = [];
  let composerText = '';

  const outcome = await runSessionHandoff({
    session: makeSession(),
    mode: 'new-chat',
    currentAgentId: 'codex',
    effectiveActiveModelId: '',
    providers: [],
    getComposerText: () => composerText,
    isStillOnSourceSession: () => true,
    updateSessionHandoffSummary: (sessionId, summary) => {
      persistedSummaries.push({ sessionId, summary });
    },
    applyHandoffDraft: (draft) => appliedDrafts.push(draft),
    generateSummaryImpl: async () => {
      // Simulate user typing into the composer while generation is in flight.
      composerText = 'Wait, also check nginx config';
      return { content: '### Goal\nSummary', source: 'llm' };
    },
    getNotesSnapshotImpl: () => ({ notes: [], noteGroups: [] }),
  });

  assert.deepEqual(outcome, { status: 'preserved-composer', source: 'llm' });
  assert.equal(persistedSummaries.length, 1);
  assert.equal(persistedSummaries[0].sessionId, 'ai_1');
  assert.equal(appliedDrafts.length, 0);
});
