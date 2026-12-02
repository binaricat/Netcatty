import type { AISession } from '../infrastructure/ai/types';

/**
 * User-configurable IndexedDB storage budget and eviction policy for AI chat
 * sessions.
 *
 * IndexedDB stores one record per session and transparently gzip-compresses
 * larger sessions (>= 16 KB). Users who keep thousands of long chats can raise
 * the budget (e.g. 500 MB, 1 GB, or unlimited = 0). When a finite budget is
 * exceeded (and cloud sync is off), the budget enforcer reclaims space down to
 * the 85% watermark by evicting the oldest and largest unprotected sessions
 * first, while the caller writes a pre-eviction disk backup.
 */

export const DEFAULT_AI_SESSION_STORAGE_BUDGET_MB = 200;
export const MIN_AI_SESSION_STORAGE_BUDGET_MB = 20;
export const MAX_AI_SESSION_STORAGE_BUDGET_MB = 2048;
export const AI_SESSION_STORAGE_BUDGET_PRESETS_MB = [50, 100, 200, 500, 1024, 0] as const;

export const AI_SESSION_COMPRESSION_THRESHOLD_BYTES = 16 * 1024;
export const AI_SESSION_EVICTION_WATERMARK_RATIO = 0.85;

export const DEFAULT_MAX_STORED_SESSIONS = 1000;
export const EXPANDED_MAX_STORED_SESSIONS = 5000;

export function normalizeAiSessionStorageBudgetMb(value: unknown): number {
  const numeric = typeof value === 'number' ? value : Number(value);
  if (!Number.isFinite(numeric)) return DEFAULT_AI_SESSION_STORAGE_BUDGET_MB;
  const rounded = Math.round(numeric);
  if (rounded <= 0) return 0; // 0 = unlimited
  return Math.min(
    MAX_AI_SESSION_STORAGE_BUDGET_MB,
    Math.max(MIN_AI_SESSION_STORAGE_BUDGET_MB, rounded),
  );
}

export function resolveMaxStoredSessionsForBudget(budgetMb: number): number {
  const normalized = normalizeAiSessionStorageBudgetMb(budgetMb);
  if (normalized === 0 || normalized > DEFAULT_AI_SESSION_STORAGE_BUDGET_MB) {
    return EXPANDED_MAX_STORED_SESSIONS;
  }
  return DEFAULT_MAX_STORED_SESSIONS;
}

const sessionBytesCache = new WeakMap<AISession, number>();

/**
 * Fast, allocation-free byte estimator for an AISession (no JSON.stringify on
 * the hot write path). Results are cached in a WeakMap keyed by the immutable
 * session object so unchanged sessions are O(1).
 */
export function estimateSessionStorageBytes(session: AISession): number {
  const cached = sessionBytesCache.get(session);
  if (cached !== undefined) return cached;

  let bytes = 256 + (session.title?.length ?? 0) * 2;
  if (session.contextCompaction?.summary) {
    bytes += session.contextCompaction.summary.length * 2;
  }
  const messages = Array.isArray(session.messages) ? session.messages : [];
  for (const msg of messages) {
    bytes += 128 + (msg.content?.length ?? 0) * 2;
    if (msg.thinking) bytes += msg.thinking.length * 2;
    if (msg.statusText) bytes += msg.statusText.length * 2;
    if (Array.isArray(msg.attachments)) {
      for (const att of msg.attachments) {
        bytes += 128
          + (att.base64Data?.length ?? 0)
          + (att.filename?.length ?? 0) * 2
          + (att.previewText?.length ?? 0) * 2;
      }
    }
    if (Array.isArray(msg.toolCalls)) {
      for (const tc of msg.toolCalls) {
        bytes += 128 + (tc.name?.length ?? 0) * 2;
        if (typeof tc.result === 'string') bytes += tc.result.length * 2;
      }
    }
    if (Array.isArray(msg.toolResults)) {
      for (const tr of msg.toolResults) {
        bytes += 96 + (typeof tr.content === 'string' ? tr.content.length * 2 : 0);
      }
    }
  }
  sessionBytesCache.set(session, bytes);
  return bytes;
}

export interface StorageBudgetEnforcementResult {
  retained: AISession[];
  evicted: AISession[];
  totalBytesBefore: number;
  totalBytesAfter: number;
}

/**
 * Enforce a byte budget across sessions.
 *
 * When `budgetMb === 0` (unlimited) or total bytes fit within the budget, all
 * sessions are returned unchanged. Otherwise, unprotected sessions are scored
 * by a blend of normalized age (older = higher) and normalized byte size
 * (larger = higher) and evicted until total bytes drop to or below 85% of the
 * budget. The newest session is always protected when no explicit protected
 * set is supplied so an active conversation is never dropped mid-turn.
 */
export function enforceAiSessionStorageBudget(
  sessions: AISession[],
  budgetMb: number,
  options?: {
    protectedIds?: ReadonlySet<string>;
    watermarkRatio?: number;
    estimateBytes?: (session: AISession) => number;
  },
): StorageBudgetEnforcementResult {
  const normalizedMb = normalizeAiSessionStorageBudgetMb(budgetMb);
  const estimate = options?.estimateBytes ?? estimateSessionStorageBytes;
  const measured = sessions.map((session) => ({
    session,
    bytes: Math.max(0, estimate(session)),
  }));
  const totalBytesBefore = measured.reduce((sum, item) => sum + item.bytes, 0);

  if (normalizedMb === 0 || measured.length <= 1) {
    return {
      retained: sessions,
      evicted: [],
      totalBytesBefore,
      totalBytesAfter: totalBytesBefore,
    };
  }

  const budgetBytes = normalizedMb * 1024 * 1024;
  if (totalBytesBefore <= budgetBytes) {
    return {
      retained: sessions,
      evicted: [],
      totalBytesBefore,
      totalBytesAfter: totalBytesBefore,
    };
  }

  const watermarkRatio = options?.watermarkRatio ?? AI_SESSION_EVICTION_WATERMARK_RATIO;
  const targetBytes = Math.floor(budgetBytes * watermarkRatio);

  // Protect explicitly specified IDs; if none were provided, protect the most
  // recently updated session so the active chat cannot be evicted by itself.
  const protectedIds = new Set<string>(options?.protectedIds ?? []);
  if (protectedIds.size === 0) {
    let newest = measured[0];
    for (const item of measured) {
      if (item.session.updatedAt > newest.session.updatedAt) newest = item;
    }
    protectedIds.add(newest.session.id);
  }

  let minUpdated = Infinity;
  let maxUpdated = -Infinity;
  let maxBytes = 1;
  for (const item of measured) {
    if (item.session.updatedAt < minUpdated) minUpdated = item.session.updatedAt;
    if (item.session.updatedAt > maxUpdated) maxUpdated = item.session.updatedAt;
    if (item.bytes > maxBytes) maxBytes = item.bytes;
  }
  const ageSpan = Math.max(1, maxUpdated - minUpdated);

  // Score evictable candidates: 55% size weight + 45% age weight so giant
  // stale sessions are reclaimed first, while small or very recent chats stay.
  const evictable = measured
    .filter((item) => !protectedIds.has(item.session.id))
    .map((item) => {
      const sizeScore = item.bytes / maxBytes;
      const ageScore = (maxUpdated - item.session.updatedAt) / ageSpan;
      const score = sizeScore * 0.55 + ageScore * 0.45;
      return { ...item, score };
    })
    .sort((a, b) => (
      b.score - a.score
      || a.session.updatedAt - b.session.updatedAt
      || b.bytes - a.bytes
      || a.session.id.localeCompare(b.session.id)
    ));

  const evictedIds = new Set<string>();
  let remainingBytes = totalBytesBefore;
  for (const candidate of evictable) {
    if (remainingBytes <= targetBytes) break;
    evictedIds.add(candidate.session.id);
    remainingBytes -= candidate.bytes;
  }

  const retained: AISession[] = [];
  const evicted: AISession[] = [];
  for (const item of measured) {
    if (evictedIds.has(item.session.id)) evicted.push(item.session);
    else retained.push(item.session);
  }

  return {
    retained,
    evicted,
    totalBytesBefore,
    totalBytesAfter: remainingBytes,
  };
}
