/**
 * Per-provider health tracking, exponential backoff, circuit breaking,
 * and toast deduplication for multi-provider cloud sync.
 *
 * Prevents a single failing or unreachable provider (e.g. blocked Google Drive
 * or expired OAuth token) from stalling healthy providers or spamming
 * repeated error notifications on every auto-sync tick.
 */

import type { CloudProvider } from './sync';

export const PROVIDER_BACKOFF_SCHEDULE_MS = [
  60_000,      // 1 minute
  120_000,     // 2 minutes
  300_000,     // 5 minutes
  900_000,     // 15 minutes
  1_800_000,   // 30 minutes (cap)
] as const;

export const DEFAULT_ERROR_NOTIFY_COOLDOWN_MS = 30 * 60_000;

export interface ProviderHealthEntry {
  consecutiveFailures: number;
  nextRetryAt: number;
  permanentFailure: boolean;
  lastError: string | null;
  lastFailureAt: number | null;
  lastNotifiedError: string | null;
  lastNotifiedAt: number | null;
}

const PERMANENT_AUTH_ERROR_RE =
  /ONEDRIVE_REAUTH_REQUIRED|invalid_grant|token.*(?:expired|revoked)|unauthorized|forbidden|access denied|\b401\b|\b403\b|re-?auth|sign in again/i;

export function isPermanentProviderError(errorMessage: string): boolean {
  return PERMANENT_AUTH_ERROR_RE.test(errorMessage);
}

export function normalizeErrorForDedup(errorMessage: string): string {
  return errorMessage
    .trim()
    .replace(/\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z?\b/g, '<ts>')
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, '<uuid>')
    .slice(0, 200);
}

export function computeProviderBackoffMs(consecutiveFailures: number): number {
  if (consecutiveFailures <= 0) return 0;
  const idx = Math.min(consecutiveFailures - 1, PROVIDER_BACKOFF_SCHEDULE_MS.length - 1);
  return PROVIDER_BACKOFF_SCHEDULE_MS[idx];
}

export class ProviderHealthTracker {
  private readonly entries = new Map<CloudProvider, ProviderHealthEntry>();

  getEntry(provider: CloudProvider): ProviderHealthEntry | null {
    const entry = this.entries.get(provider);
    return entry ? { ...entry } : null;
  }

  /**
   * Returns true if this provider should participate in an automatic sync cycle.
   * Manual syncs bypass this check and call `resetAll()` / `resetProvider()`.
   */
  isEligibleForAutoSync(provider: CloudProvider, now = Date.now()): boolean {
    const entry = this.entries.get(provider);
    if (!entry) return true;
    if (entry.permanentFailure) return false;
    return now >= entry.nextRetryAt;
  }

  recordSuccess(provider: CloudProvider): void {
    this.entries.delete(provider);
  }

  recordFailure(provider: CloudProvider, errorMessage: string, now = Date.now()): ProviderHealthEntry {
    const prev = this.entries.get(provider);
    const consecutiveFailures = (prev?.consecutiveFailures ?? 0) + 1;
    const permanentFailure = isPermanentProviderError(errorMessage);
    const nextRetryAt = permanentFailure
      ? Number.POSITIVE_INFINITY
      : now + computeProviderBackoffMs(consecutiveFailures);

    const next: ProviderHealthEntry = {
      consecutiveFailures,
      nextRetryAt,
      permanentFailure,
      lastError: errorMessage,
      lastFailureAt: now,
      lastNotifiedError: prev?.lastNotifiedError ?? null,
      lastNotifiedAt: prev?.lastNotifiedAt ?? null,
    };
    this.entries.set(provider, next);
    return { ...next };
  }

  /**
   * Deduplicates error toast notifications per provider: notifies on the first
   * occurrence of an error, when the error class changes, or after the
   * notification cooldown window elapses.
   */
  shouldNotifyError(
    provider: CloudProvider,
    errorMessage: string,
    now = Date.now(),
    cooldownMs = DEFAULT_ERROR_NOTIFY_COOLDOWN_MS,
  ): boolean {
    const normalized = normalizeErrorForDedup(errorMessage);
    const prev = this.entries.get(provider);
    if (
      prev
      && prev.lastNotifiedError === normalized
      && prev.lastNotifiedAt != null
      && now - prev.lastNotifiedAt < cooldownMs
    ) {
      return false;
    }

    const updated: ProviderHealthEntry = prev
      ? { ...prev, lastNotifiedError: normalized, lastNotifiedAt: now }
      : {
          consecutiveFailures: 1,
          nextRetryAt: now,
          permanentFailure: isPermanentProviderError(errorMessage),
          lastError: errorMessage,
          lastFailureAt: now,
          lastNotifiedError: normalized,
          lastNotifiedAt: now,
        };
    this.entries.set(provider, updated);
    return true;
  }

  resetProvider(provider: CloudProvider): void {
    this.entries.delete(provider);
  }

  resetAll(): void {
    this.entries.clear();
  }
}

export const sharedProviderHealthTracker = new ProviderHealthTracker();
