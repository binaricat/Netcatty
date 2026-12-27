import { sliceHead } from '../textBoundaries';

export interface ToolResultDedupEntry {
  fingerprint: string;
  toolName: string;
  turnNumber: number;
  preview: string;
}

export interface TerminalWriteIdentity {
  fingerprint: string;
  toolCallId: string;
}

interface CompletedWrite {
  toolCallId: string;
  result: unknown;
}

export class ToolResultDedup {
  private turnNumber = 0;
  private readonly cache = new Map<string, ToolResultDedupEntry>();
  private readonly consumedBudgets = new Map<string, number>();
  private readonly completedWrites = new Map<string, CompletedWrite[]>();
  private replayableWrites = new Map<string, CompletedWrite[]>();
  private readonly terminalJobSessions = new Map<string, string>();
  private writeReplayEnabled = false;

  beginTurn(): void {
    this.turnNumber += 1;
    this.consumedBudgets.clear();
    this.completedWrites.clear();
    this.replayableWrites.clear();
    this.writeReplayEnabled = false;
  }

  reset(): void {
    this.cache.clear();
    this.turnNumber = 0;
    this.consumedBudgets.clear();
    this.completedWrites.clear();
    this.replayableWrites.clear();
    this.terminalJobSessions.clear();
    this.writeReplayEnabled = false;
  }

  rememberCompletedWrite(fingerprint: string, toolCallId: string, result: unknown): void {
    const results = this.completedWrites.get(fingerprint) ?? [];
    results.push({ toolCallId, result });
    this.completedWrites.set(fingerprint, results);
  }

  rememberTerminalJobSession(jobId: string, sessionId: string): void {
    this.terminalJobSessions.set(jobId, sessionId);
  }

  terminalSessionForJob(jobId: string): string | undefined {
    return this.terminalJobSessions.get(jobId);
  }

  enableWriteReplay(preserved: readonly TerminalWriteIdentity[] = []): void {
    this.replayableWrites = new Map(
      Array.from(this.completedWrites, ([fingerprint, results]) => [fingerprint, [...results]]),
    );
    this.writeReplayEnabled = true;
    // The same command can have multiple completions (and distinct job IDs).
    // Compaction preserves the newest calls, even if a provider reuses an ID.
    for (const { fingerprint, toolCallId } of preserved) {
      const results = this.replayableWrites.get(fingerprint);
      if (!results) continue;
      for (let i = results.length - 1; i >= 0; i--) {
        if (results[i].toolCallId !== toolCallId) continue;
        results.splice(i, 1);
        break;
      }
    }
  }

  replayCompletedWrite(fingerprint: string): unknown | undefined {
    if (!this.writeReplayEnabled) return undefined;
    const results = this.replayableWrites.get(fingerprint);
    const result = results?.shift()?.result;
    if (results?.length === 0) this.replayableWrites.delete(fingerprint);
    return result;
  }

  remainingBudget(key: string, limit: number): number {
    const consumed = this.consumedBudgets.get(key) ?? 0;
    return Math.max(0, limit - consumed);
  }

  takeBudget(key: string, requested: number, limit: number): number {
    const consumed = this.consumedBudgets.get(key) ?? 0;
    const granted = Math.max(0, Math.min(requested, limit - consumed));
    this.consumedBudgets.set(key, consumed + granted);
    return granted;
  }

  refundBudget(key: string, amount: number): void {
    if (!Number.isFinite(amount) || amount <= 0) return;
    const consumed = this.consumedBudgets.get(key) ?? 0;
    const next = Math.max(0, consumed - Math.floor(amount));
    if (next === 0) {
      this.consumedBudgets.delete(key);
    } else {
      this.consumedBudgets.set(key, next);
    }
  }

  fingerprintFor(toolName: string, key: string): string {
    return `${toolName}:${key}`;
  }

  check(fingerprint: string): ToolResultDedupEntry | undefined {
    return this.cache.get(fingerprint);
  }

  remember(toolName: string, fingerprint: string, preview: string): void {
    this.cache.set(fingerprint, {
      fingerprint,
      toolName,
      turnNumber: this.turnNumber,
      preview: sliceHead(preview, 160),
    });
  }

  buildCachedNotice(entry: ToolResultDedupEntry): string {
    return `[cached] same as turn ${entry.turnNumber} for ${entry.toolName}`;
  }
}

export function hashScopeKey(parts: Array<string | undefined>): string {
  return parts.filter(Boolean).join('|');
}

export function bulkSessionIds(value: unknown): string[] | undefined {
  let ids = value;
  if (typeof ids === 'string') {
    try { ids = JSON.parse(ids); } catch { return undefined; }
  }
  // Mirror the bridge's ID normalization for queueing and replay only.
  // The bridge still validates the original arguments before every dispatch.
  if (!Array.isArray(ids) || ids.length < 2 || ids.length > 20
    || ids.some(id => typeof id !== 'string' || !id.trim())) return undefined;
  const normalized = ids.map((id: string) => id.trim());
  return new Set(normalized).size === normalized.length ? normalized : undefined;
}

export function isBulkTerminalWrite(name: string): name is 'terminal_execute_bulk' | 'terminal_start_bulk' {
  return name === 'terminal_execute_bulk' || name === 'terminal_start_bulk';
}

export function buildTerminalWriteFingerprint(
  toolName: 'terminal_execute' | 'terminal_start' | 'terminal_execute_bulk' | 'terminal_start_bulk',
  chatSessionId: string | undefined,
  args: { sessionId?: unknown; sessionIds?: unknown; command?: unknown },
): string | undefined {
  if (isBulkTerminalWrite(toolName)) {
    const ids = bulkSessionIds(args.sessionIds);
    // Order and tailLines change presentation, not what runs on each host.
    return ids && typeof args.command === 'string'
      ? JSON.stringify([toolName, chatSessionId, ids.sort(), args.command])
      : undefined;
  }
  if (typeof args.sessionId !== 'string' || typeof args.command !== 'string') return undefined;
  const fingerprintToolName = toolName === 'terminal_start' ? 'terminal.start:write' : toolName;
  return `${fingerprintToolName}:${hashScopeKey([chatSessionId, args.sessionId, args.command])}`;
}

export function previewToolResult(result: unknown): string {
  if (typeof result === 'string') return sliceHead(result, 160);
  try {
    return sliceHead(JSON.stringify(result), 160);
  } catch {
    return sliceHead(String(result), 160);
  }
}

export function hashToolResult(result: unknown): string {
  let value: string;
  try {
    value = typeof result === 'string' ? result : JSON.stringify(result);
  } catch {
    value = String(result);
  }
  let hash = 0x811c9dc5;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(36);
}
