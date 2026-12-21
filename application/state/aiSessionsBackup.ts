import type { AISession } from '../../infrastructure/ai/types';
import { aiSessionTranscriptsEqual, mergeAiSessionLists } from '../../domain/syncMerge';

/**
 * Renderer-side logic for the AI session durability layer (issue #4015 R2
 * follow-up): a disk mirror of the localStorage session store plus a
 * restore-on-empty-store boot path. The IPC plumbing lives in
 * `electron/bridges/aiSessionsBackupBridge.cjs`; this module keeps the
 * decisions pure so they can be tested without Electron.
 */

/** Debounce window: at most one backup write per mutation burst (~2s). */
export const AI_SESSIONS_BACKUP_DEBOUNCE_MS = 2000;

export interface AiSessionsBackupBridge {
  aiSessionsBackupWrite?: (payload: { json: string }) => Promise<{ ok: boolean }>;
  aiSessionsBackupReadLatest?: () => Promise<{ ok: boolean; json?: string }>;
  aiSessionsBackupExport?: (payload: { json: string }) => Promise<{ success: boolean; filePath?: string }>;
  aiSessionsBackupImport?: () => Promise<{ success: boolean; json?: string; canceled?: boolean }>;
}

/**
 * Parse the live sessions store once, returning both whether it is usable and
 * its sessions. The history is often several MB; the helpers below used to
 * parse it twice per call, and mount ran them back to back (five parses).
 */
export function parseSessionsStore(raw: string | null | undefined): { valid: boolean; sessions: AISession[] } {
  if (raw == null || raw === '') return { valid: false, sessions: [] };
  try {
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed)
      ? { valid: true, sessions: parsed as AISession[] }
      : { valid: false, sessions: [] };
  } catch {
    return { valid: false, sessions: [] };
  }
}

/** Restore only when the live store is missing or malformed. A valid empty
 * array represents an intentional deletion and must remain authoritative. */
export function isMissingOrCorruptSessionsStore(raw: string | null | undefined): boolean {
  return !parseSessionsStore(raw).valid;
}

/** Read the live sessions array from a raw localStorage string. Returns [] when
 * missing/corrupt (including parseable non-arrays such as `{}`), so callers never
 * treat a non-array as AISession[]. */
export function readLiveSessionsArray(raw: string | null | undefined): AISession[] {
  return parseSessionsStore(raw).sessions;
}

/**
 * Parse a backup payload into sessions. Returns null when the payload is
 * corrupt or malformed (ignored gracefully); also drops entries without a
 * usable required fields. Backup generations are written by the same serializer as the
 * live store, so entries are expected to be full AISession objects.
 */

export function parseBackupSessions(json: string | null | undefined): AISession[] | null {
  if (typeof json !== 'string' || json === '') return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(json);
  } catch {
    return null;
  }
  if (!Array.isArray(parsed)) return null;
  const sessions = parsed.filter(
    (entry): entry is AISession => (
      typeof entry === 'object' && entry !== null
      && typeof (entry as AISession).id === 'string'
      && typeof (entry as AISession).title === 'string'
      && typeof (entry as AISession).agentId === 'string'
      && typeof (entry as AISession).scope === 'object'
      && (entry as AISession).scope !== null
      && typeof (entry as AISession).scope.type === 'string'
      && Array.isArray((entry as AISession).messages)
      && (entry as AISession).messages.every(message => (
        typeof message === 'object' && message !== null
        && typeof message.id === 'string'
        && typeof message.role === 'string'
        && typeof message.content === 'string'
        && typeof message.timestamp === 'number'
        && Number.isFinite(message.timestamp)
      ))
      && typeof (entry as AISession).updatedAt === 'number'
      && Number.isFinite((entry as AISession).updatedAt)
    ),
  );
  return sessions.length > 0 ? sessions : null;
}

/**
 * Decide whether to restore on boot: only when the live store is missing or corrupt AND
 * the backup actually contains at least one session.
 */
export function shouldRestoreFromBackup(
  liveRaw: string | null | undefined,
  backupJson: string | null | undefined,
): boolean {
  if (!isMissingOrCorruptSessionsStore(liveRaw)) return false;
  const sessions = parseBackupSessions(backupJson);
  return sessions != null && sessions.length > 0;
}

/**
 * Merge an imported backup into the current store: entries are keyed by id
 * and the newer `updatedAt` wins. Explicit user action, so it may overwrite
 * the live store (unlike the boot restore, which is empty-only).
 */
export function mergeImportedSessions(current: AISession[], imported: AISession[]): AISession[] {
  const byId = new Map<string, AISession>();
  for (const session of current) byId.set(session.id, session);
  for (const session of imported) {
    const existing = byId.get(session.id);
    if (!existing || (session.updatedAt ?? 0) >= (existing.updatedAt ?? 0)) {
      byId.set(session.id, session);
    }
  }
  return Array.from(byId.values()).sort((a, b) => (b.updatedAt ?? 0) - (a.updatedAt ?? 0));
}

export type AiSessionsImportMode = 'merge' | 'replace';
export type AiSessionsImportResult = Record<'added' | 'merged' | 'replaced' | 'skipped', number>;

/** Explicit file imports keep local turns and bindings unless replacement was selected. */
export function planAiSessionsImport(
  current: AISession[],
  imported: AISession[],
  mode: AiSessionsImportMode,
  shouldSkip: (id: string) => boolean,
) {
  const byId = new Map(current.map(session => [session.id, session]));
  const changes = new Map<string, Exclude<keyof AiSessionsImportResult, 'skipped'>>();
  const resetNativeSessions: string[] = [];
  const uniqueImported = mergeImportedSessions([], imported);
  for (const entry of uniqueImported) {
    if (shouldSkip(entry.id)) continue;
    const previous = byId.get(entry.id);
    if (!previous) {
      const addedEntry = mode === 'replace'
        ? {
            ...entry,
            historyReset: {
              at: Math.max(Date.now(), (entry.historyReset?.at ?? 0) + 1),
              id: crypto.randomUUID(),
            },
          }
        : entry;
      byId.set(entry.id, addedEntry);
      changes.set(entry.id, 'added');
      continue;
    }
    if (mode === 'merge' && entry.agentId !== previous.agentId) continue;
    const reset = mode === 'replace'
      ? { at: Math.max(Date.now(), (previous.historyReset?.at ?? 0) + 1, (entry.historyReset?.at ?? 0) + 1), id: crypto.randomUUID() }
      : previous.historyReset;
    const candidate = mode === 'replace'
      ? {
          ...entry,
          // Keep the backup's exact message membership while hydrating any
          // metadata-only attachments from matching local messages.
          messages: mergeAiSessionLists([previous], [{ ...entry, historyReset: reset }])[0].messages,
        }
      : {
          ...mergeAiSessionLists([previous], [{ ...entry, historyReset: previous.historyReset }])[0],
          scope: previous.scope,
          scopeDangling: previous.scopeDangling,
          scopeOrigin: previous.scopeOrigin,
          workspaceNameSnapshot: previous.workspaceNameSnapshot,
        };
    const transcriptChanged = previous.agentId !== candidate.agentId || !aiSessionTranscriptsEqual(previous, candidate);
    const next = {
      ...candidate,
      historyReset: reset,
      externalSessionId: transcriptChanged ? undefined : previous.externalSessionId,
    };
    if (JSON.stringify(previous) === JSON.stringify(next)) continue;
    byId.set(entry.id, next);
    changes.set(entry.id, mode === 'replace' ? 'replaced' : 'merged');
    if (transcriptChanged) resetNativeSessions.push(entry.id);
  }
  return { sessions: [...byId.values()], changes, resetNativeSessions, importCount: uniqueImported.length };
}

export type BackupMirrorInput = string | (() => string);

/**
 * Debounced mirror scheduler. One rolling timer per process: the last
 * mutation batch wins, and the write happens `debounceMs` after the batch
 * settles (at most once per batch, per the durability spec).
 * Accepts either a pre-serialized JSON string or a lazy serializer invoked
 * only when the debounce timer or `flushNow()` actually runs.
 */
export class DebouncedBackupMirror {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private pendingInput: BackupMirrorInput | null = null;

  constructor(
    private readonly write: (json: string) => void,
    private readonly debounceMs: number = AI_SESSIONS_BACKUP_DEBOUNCE_MS,
  ) {}

  private emit(input: BackupMirrorInput) {
    const json = typeof input === 'function' ? input() : input;
    this.write(json);
  }

  schedule(input: BackupMirrorInput) {
    this.pendingInput = input;
    if (this.timer) clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.timer = null;
      const pending = this.pendingInput;
      this.pendingInput = null;
      if (pending != null) this.emit(pending);
    }, this.debounceMs);
  }

  flushNow() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    const pending = this.pendingInput;
    this.pendingInput = null;
    if (pending != null) this.emit(pending);
  }

  reset() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = null;
    this.pendingInput = null;
  }
}
