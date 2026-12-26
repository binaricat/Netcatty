import assert from 'node:assert/strict';
import test from 'node:test';
import {
  captureHandoffSourceRevision,
  isHandoffSourceSessionUnchanged,
  runSessionHandoff,
} from './useSessionHandoff';
import { buildUndoLastTurnBranch } from '../../domain/aiUndoLastTurn';
import type { AIDraft, AISession, AISessionHandoffSummary } from '../../infrastructure/ai/types';
import type { VaultNote } from '../../domain/models';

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

test('overlapping handoffs re-read the source link before saving the generated note', async () => {
  let current = makeSession();
  let notes: VaultNote[] = [];
  const releases: Array<() => void> = [];
  const save = (content: string) => runSessionHandoff({
    session: current, mode: 'save-note', currentAgentId: 'codex', effectiveActiveModelId: '',
    providers: [], getComposerText: () => '', isStillOnSourceSession: () => true,
    getLatestSession: () => current,
    applyHandoffDraft: () => {},
    updateSessionHandoffSummary: (_, handoffSummary) => { current = { ...current, handoffSummary }; },
    generateSummaryImpl: async () => {
      await new Promise<void>(resolve => { releases.push(resolve); });
      return { content, source: 'local' };
    },
    getNotesSnapshotImpl: () => ({ notes, noteGroups: [] }),
    getNotesActionsImpl: () => ({
      updateNotes: next => { notes = next; return true; },
      updateNoteGroups: () => {},
    }),
  });
  const first = save('first');
  const second = save('second');
  releases[0]();
  await first;
  releases[1]();
  await second;
  assert.equal(notes.length, 1);
  assert.equal(notes[0].id, current.handoffSummary?.noteId);
  assert.match(notes[0].content, /second/);
});

test('retry reuses a failed first handoff note without linking it until persistence succeeds', async () => {
  const session = makeSession();
  let notes: VaultNote[] = [];
  let linked: string | undefined;
  let persisted = false;
  const actions = {
    updateNotes: (next: VaultNote[]) => { notes = next; return persisted; },
    updateNoteGroups: () => {},
  };
  const save = (content: string) => runSessionHandoff({
    session, mode: 'save-note', currentAgentId: 'codex', effectiveActiveModelId: '',
    providers: [], getComposerText: () => '', isStillOnSourceSession: () => true,
    applyHandoffDraft: () => {},
    updateSessionHandoffSummary: (_, summary) => { linked = summary.noteId; },
    generateSummaryImpl: async () => ({ content, source: 'local' }),
    getNotesSnapshotImpl: () => ({ notes, noteGroups: [] }),
    getNotesActionsImpl: () => actions,
  });

  assert.equal((await save('first')).status, 'note-write-failed');
  const id = notes[0].id;
  assert.equal((await save('second')).status, 'note-write-failed');
  assert.equal(linked, undefined);
  assert.equal(notes.length, 1);
  persisted = true;
  assert.equal((await save('third')).status, 'note-saved');
  assert.equal(notes.length, 1);
  assert.equal(notes[0].id, id);
  assert.equal(linked, id);
  assert.match(notes[0].content, /third/);
});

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

test('undo branches do not inherit handoff note links and save-note refuses to overwrite another session note', async () => {
  const original = {
    ...makeSession(),
    handoffSummary: {
      content: 'Original summary',
      createdAt: 2_500,
      source: 'local' as const,
      noteId: 'note-orig',
    },
  };
  const branched = buildUndoLastTurnBranch(original, { newId: 'ai_branch', now: 3_000 });
  assert.ok(branched);
  assert.equal(branched.session.handoffSummary, undefined);

  // Even if a legacy/branched session somehow still carries another session's noteId,
  // saving a handoff note must create a new note rather than overwriting the original note.
  const originalNote: VaultNote = {
    id: 'note-orig',
    title: 'Handoff: Debug S3 sync',
    content: '# Handoff: Debug S3 sync\n\n- Source Session ID: `ai_1`\n\nOriginal body',
    createdAt: 2_500,
    updatedAt: 2_500,
  };
  let savedNotes: VaultNote[] = [originalNote];
  const outcome = await runSessionHandoff({
    session: { ...makeSession(), id: 'ai_branch', handoffSummary: original.handoffSummary },
    mode: 'save-note',
    currentAgentId: 'codex',
    effectiveActiveModelId: '',
    providers: [],
    getComposerText: () => '',
    isStillOnSourceSession: () => true,
    applyHandoffDraft: () => {},
    generateSummaryImpl: async () => ({ content: 'Branch summary', source: 'local' }),
    getNotesActionsImpl: () => ({
      updateNotes: (next) => {
        savedNotes = next;
        return true;
      },
      updateNoteGroups: () => {},
    }),
    getNotesSnapshotImpl: () => ({ notes: savedNotes, noteGroups: [] }),
  });

  assert.equal(outcome.status, 'note-saved');
  assert.equal(savedNotes.length, 2);
  assert.equal(savedNotes.find((n) => n.id === 'note-orig')?.content, originalNote.content);
  assert.notEqual(outcome.status === 'note-saved' ? outcome.noteId : '', 'note-orig');
});

test('isHandoffSourceSessionUnchanged invalidates draft application when a follow-up turn starts', () => {
  const initial = makeSession();
  const snapshot = captureHandoffSourceRevision(initial);

  assert.equal(
    isHandoffSourceSessionUnchanged(snapshot, initial, { isStreaming: false, isSending: false }),
    true,
  );
  // Follow-up turn appended to messages (even if composer was cleared back to empty).
  const withFollowUp: AISession = {
    ...initial,
    messages: [
      ...initial.messages,
      { id: 'm3', role: 'user', content: 'Follow-up question', timestamp: 3_000 },
    ],
  };
  assert.equal(
    isHandoffSourceSessionUnchanged(snapshot, withFollowUp, { isStreaming: false, isSending: false }),
    false,
  );
  // Active sending or streaming also invalidates switching to the stale draft.
  assert.equal(
    isHandoffSourceSessionUnchanged(snapshot, initial, { isStreaming: true, isSending: false }),
    false,
  );
  assert.equal(
    isHandoffSourceSessionUnchanged(snapshot, initial, { isStreaming: false, isSending: true }),
    false,
  );
});

test('runSessionHandoff preserves concurrent attachment additions when composer text is unchanged', async () => {
  const persistedSummaries: Array<{ sessionId: string; summary: AISessionHandoffSummary }> = [];
  const appliedDrafts: AIDraft[] = [];
  let draftTokens: string[] = [];

  const outcome = await runSessionHandoff({
    session: makeSession(),
    mode: 'new-chat',
    currentAgentId: 'codex',
    effectiveActiveModelId: '',
    providers: [],
    getComposerText: () => '',
    getComposerDraftTokens: () => draftTokens,
    isStillOnSourceSession: () => true,
    updateSessionHandoffSummary: (sessionId, summary) => {
      persistedSummaries.push({ sessionId, summary });
    },
    applyHandoffDraft: (draft) => appliedDrafts.push(draft),
    generateSummaryImpl: async () => {
      // User attaches a file or Vault Note while summary generation is pending.
      draftTokens = ['att:file-1:note-42:architecture.md'];
      return { content: '### Goal\nSummary', source: 'llm' };
    },
    getNotesSnapshotImpl: () => ({ notes: [], noteGroups: [] }),
  });

  assert.deepEqual(outcome, { status: 'preserved-composer', source: 'llm' });
  assert.equal(persistedSummaries.length, 1);
  assert.equal(appliedDrafts.length, 0);
});
