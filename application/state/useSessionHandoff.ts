import { useCallback, useRef, useState, type MutableRefObject } from 'react';
import type {
  AIDraft,
  AISession,
  AISessionHandoffSummary,
  ProviderConfig,
} from '../../infrastructure/ai/types';
import {
  buildHandoffVaultNote,
  formatHandoffDraftPrompt,
  generateSessionHandoffSummary,
} from '../../infrastructure/ai/sessionHandoff';
import { getNotesActions, getNotesSnapshot, type NotesActions } from './notesStore';
import { latestAISessionsSnapshot } from './aiStateSnapshots';

export type HandoffActionMode = 'new-chat' | 'save-note';

export type HandoffExecutionOutcome =
  | { status: 'skipped' }
  | { status: 'aborted' }
  | { status: 'note-unavailable' }
  | { status: 'note-write-failed' }
  | { status: 'note-saved'; noteId: string; noteTitle: string; source: 'llm' | 'local' }
  | { status: 'preserved-composer'; source: 'llm' | 'local' }
  | { status: 'draft-ready'; source: 'llm' | 'local' };

export interface RunSessionHandoffDeps {
  session: AISession;
  mode: HandoffActionMode;
  currentAgentId: string;
  effectiveActiveProvider?: ProviderConfig | null;
  effectiveActiveModelId: string;
  providers: readonly ProviderConfig[];
  resolvedLocale?: string;
  getComposerText: () => string;
  getComposerDraftTokens?: () => readonly string[];
  isStillOnSourceSession: () => boolean;
  getLatestSession?: (id: string) => AISession | undefined;
  updateSessionHandoffSummary?: (sessionId: string, summary: AISessionHandoffSummary) => void;
  applyHandoffDraft: (draft: AIDraft) => void;
  generateSummaryImpl?: typeof generateSessionHandoffSummary;
  getNotesActionsImpl?: typeof getNotesActions;
  getNotesSnapshotImpl?: typeof getNotesSnapshot;
  now?: () => number;
}

export interface HandoffSourceRevision {
  sessionId: string;
  messageCount: number;
  lastMessageId?: string;
  lastMessageContent?: string;
  lastMessageUpdatedAt?: number;
}

export function captureHandoffSourceRevision(session: AISession): HandoffSourceRevision {
  const lastMessage = session.messages[session.messages.length - 1];
  return {
    sessionId: session.id,
    messageCount: session.messages.length,
    lastMessageId: lastMessage?.id,
    lastMessageContent: lastMessage?.content,
    lastMessageUpdatedAt: lastMessage?.updatedAt,
  };
}

export function isHandoffSourceSessionUnchanged(
  snapshot: HandoffSourceRevision,
  current: AISession | null | undefined,
  runState: { isStreaming: boolean; isSending: boolean },
): boolean {
  if (!current || current.id !== snapshot.sessionId) return false;
  if (runState.isStreaming || runState.isSending) return false;
  if (current.messages.length !== snapshot.messageCount) return false;
  const lastMessage = current.messages[current.messages.length - 1];
  return (
    lastMessage?.id === snapshot.lastMessageId
    && lastMessage?.content === snapshot.lastMessageContent
    && lastMessage?.updatedAt === snapshot.lastMessageUpdatedAt
  );
}

function haveSameStringSequence(
  a: readonly string[],
  b: readonly string[],
): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

// Failed writes still publish the draft to this vault's in-memory catalog.
// Keep only a retry reference, never an unconfirmed link in synced chat data.
const pendingHandoffNotes = new WeakMap<NotesActions, Map<string, { id: string; updatedAt: number }>>();

function isHandoffNoteOwnedByOtherSession(noteContent: string, sessionId: string): boolean {
  const match = /Source Session ID:\s*`([^`]+)`/.exec(noteContent);
  return Boolean(match && match[1] !== sessionId);
}

/**
 * Pure-dependency orchestrator for generating a handoff summary, optionally
 * persisting a linked Vault Note (honoring write failures), and seeding a new
 * chat draft without clobbering concurrent composer edits or tab switches.
 */
export async function runSessionHandoff(
  deps: RunSessionHandoffDeps,
): Promise<HandoffExecutionOutcome> {
  const {
    session,
    mode,
    currentAgentId,
    effectiveActiveProvider,
    effectiveActiveModelId,
    providers,
    resolvedLocale,
    getComposerText,
    getComposerDraftTokens = () => [],
    isStillOnSourceSession,
    updateSessionHandoffSummary,
    applyHandoffDraft,
    generateSummaryImpl = generateSessionHandoffSummary,
    getNotesActionsImpl = getNotesActions,
    getNotesSnapshotImpl = getNotesSnapshot,
    now = Date.now,
  } = deps;

  if (!session || session.messages.length === 0) {
    return { status: 'skipped' };
  }

  const initialComposerText = getComposerText();
  const initialDraftTokens = [...getComposerDraftTokens()];
  const summaryProvider = effectiveActiveProvider && effectiveActiveModelId.trim()
    ? { ...effectiveActiveProvider, defaultModel: effectiveActiveModelId.trim() }
    : providers.find((provider) => provider.enabled && provider.defaultModel?.trim()) ?? null;

  const generated = await generateSummaryImpl(session, {
    config: summaryProvider,
    language: resolvedLocale,
  });
  const timestamp = now();
  // Retained panels can finish generation for the same session in either
  // order. Read the shared link immediately before the synchronous note write.
  const latest = deps.getLatestSession ? deps.getLatestSession(session.id) : session;
  if (!latest || latest.id !== session.id) return { status: 'skipped' };
  let linkedNoteId = latest.handoffSummary?.noteId;
  let linkedNoteTitle: string | undefined;

  if (mode === 'save-note') {
    const notesActions = getNotesActionsImpl();
    if (!notesActions) {
      return { status: 'note-unavailable' };
    }
    const existingNotes = [...getNotesSnapshotImpl().notes];
    const candidateNote = linkedNoteId
      ? existingNotes.find((note) => note.id === linkedNoteId)
      : undefined;
    const pending = pendingHandoffNotes.get(notesActions);
    const retry = pending?.get(session.id);
    const existingNote = candidateNote && !isHandoffNoteOwnedByOtherSession(candidateNote.content, session.id)
      ? candidateNote
      : retry && existingNotes.find(note => note.id === retry.id && note.updatedAt === retry.updatedAt);
    const savedNote = buildHandoffVaultNote({
      session,
      summary: generated.content,
      existingNote,
      now: timestamp,
    });
    const nextNotes = existingNote
      ? existingNotes.map((note) => (note.id === existingNote.id ? savedNote : note))
      : [savedNote, ...existingNotes];
    const writeResult = notesActions.updateNotes(nextNotes);
    if (writeResult === false) {
      if (savedNote.id !== linkedNoteId) {
        const drafts = pending ?? new Map();
        drafts.set(session.id, { id: savedNote.id, updatedAt: savedNote.updatedAt });
        pendingHandoffNotes.set(notesActions, drafts);
      }
      return { status: 'note-write-failed' };
    }
    pending?.delete(session.id);
    linkedNoteId = savedNote.id;
    linkedNoteTitle = savedNote.title;
  } else if (linkedNoteId) {
    linkedNoteTitle = getNotesSnapshotImpl().notes.find((note) => note.id === linkedNoteId)?.title;
  }

  updateSessionHandoffSummary?.(session.id, {
    content: generated.content,
    createdAt: timestamp,
    source: generated.source,
    ...(linkedNoteId ? { noteId: linkedNoteId } : {}),
  });

  if (mode === 'save-note') {
    return {
      status: 'note-saved',
      noteId: linkedNoteId!,
      noteTitle: linkedNoteTitle || session.title,
      source: generated.source,
    };
  }

  if (
    !isStillOnSourceSession()
    || getComposerText() !== initialComposerText
    || !haveSameStringSequence(getComposerDraftTokens(), initialDraftTokens)
  ) {
    return { status: 'preserved-composer', source: generated.source };
  }

  const handoffPrompt = formatHandoffDraftPrompt({
    sourceSessionTitle: session.title,
    sourceSessionId: session.id,
    summary: generated.content,
    noteTitle: linkedNoteTitle,
  });

  applyHandoffDraft({
    text: handoffPrompt,
    agentId: currentAgentId,
    attachments: [],
    selectedUserSkillSlugs: [],
    handoffFromSessionId: session.id,
    handoffFromSessionTitle: session.title,
    updatedAt: timestamp,
  });

  return { status: 'draft-ready', source: generated.source };
}

export interface UseSessionHandoffOptions {
  activeSessionRef: MutableRefObject<AISession | null>;
  sendEpochRef: MutableRefObject<number>;
  getComposerText: () => string;
  getComposerDraftTokens?: () => readonly string[];
  currentAgentId: string;
  effectiveActiveProvider?: ProviderConfig | null;
  effectiveActiveModelId: string;
  providers: readonly ProviderConfig[];
  resolvedLocale?: string;
  isStreaming: boolean;
  isSending: boolean;
  updateSessionHandoffSummary?: (sessionId: string, summary: AISessionHandoffSummary) => void;
  applyHandoffDraft: (draft: AIDraft) => void;
  onOutcome?: (outcome: HandoffExecutionOutcome) => void;
  onError?: (error: unknown) => void;
}

export function useSessionHandoff(options: UseSessionHandoffOptions) {
  const {
    activeSessionRef,
    sendEpochRef,
    getComposerText,
    getComposerDraftTokens,
    currentAgentId,
    effectiveActiveProvider,
    effectiveActiveModelId,
    providers,
    resolvedLocale,
    isStreaming,
    isSending,
    updateSessionHandoffSummary,
    applyHandoffDraft,
    onOutcome,
    onError,
  } = options;

  const [isGeneratingHandoff, setIsGeneratingHandoff] = useState(false);
  const latestRunStateRef = useRef({ isStreaming, isSending });
  latestRunStateRef.current = { isStreaming, isSending };

  const handleHandoff = useCallback(async (mode: HandoffActionMode = 'new-chat') => {
    const session = activeSessionRef.current;
    if (!session || session.messages.length === 0 || isStreaming || isSending || isGeneratingHandoff) {
      return;
    }

    const sourceEpoch = sendEpochRef.current;
    const sourceRevision = captureHandoffSourceRevision(session);
    setIsGeneratingHandoff(true);
    try {
      const outcome = await runSessionHandoff({
        session,
        mode,
        currentAgentId,
        effectiveActiveProvider,
        effectiveActiveModelId,
        providers,
        resolvedLocale,
        getComposerText,
        getComposerDraftTokens,
        getLatestSession: id => latestAISessionsSnapshot === null
          ? session
          : latestAISessionsSnapshot.find(item => item.id === id),
        isStillOnSourceSession: () => (
          sendEpochRef.current === sourceEpoch
          && isHandoffSourceSessionUnchanged(
            sourceRevision,
            activeSessionRef.current,
            latestRunStateRef.current,
          )
        ),
        updateSessionHandoffSummary,
        applyHandoffDraft,
      });
      onOutcome?.(outcome);
    } catch (error) {
      if (error instanceof Error && error.name === 'AbortError') return;
      onError?.(error);
    } finally {
      setIsGeneratingHandoff(false);
    }
  }, [
    activeSessionRef,
    applyHandoffDraft,
    currentAgentId,
    effectiveActiveModelId,
    effectiveActiveProvider,
    getComposerDraftTokens,
    getComposerText,
    isGeneratingHandoff,
    isSending,
    isStreaming,
    onError,
    onOutcome,
    providers,
    resolvedLocale,
    sendEpochRef,
    updateSessionHandoffSummary,
  ]);

  return {
    isGeneratingHandoff,
    handleHandoff,
  };
}
