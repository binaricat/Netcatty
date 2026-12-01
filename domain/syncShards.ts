/**
 * Sharded Incremental AI Session Sync (Domain Types & Pure Planner)
 *
 * Stores large, frequently-mutated AI chat sessions as content-addressed,
 * immutable encrypted shard objects referenced by a lightweight manifest
 * inside `netcatty-vault.json`.
 *
 * Safety invariants:
 * - Shard keys are namespaced by the DEK fingerprint (`keyId`), session ID
 *   hash, and content hash: `netcatty-shard-<8hexKeyId>-<16hexId>-<16hexContent>.enc`.
 *   Two devices generating distinct DEKs during concurrent initial migration
 *   never write to the same object key.
 * - Strict key format validation prevents path traversal or directory quirks.
 * - Two-phase commit: upload new shards first, then commit manifest in the
 *   core vault.
 * - Retention-window GC: superseded shards are recorded in `retiredShards`
 *   and kept for at least 24 hours so concurrent writers that preflighted an
 *   older manifest cannot end up referencing a prematurely deleted shard.
 * - Fail-closed reads: any missing or hash-mismatched shard aborts the cycle
 *   instead of treating the session as deleted.
 */

import type { AISession } from '../infrastructure/ai/types';

export type AiSessionSyncStorageMode = 'legacy' | 'sharded';

/** Minimum retention window before a superseded shard may be garbage-collected (24 hours). */
export const SHARD_GC_RETENTION_MS = 24 * 60 * 60 * 1000;

export interface AiSessionShardEntryV1 {
  /** Original AISession.id */
  id: string;
  /** Flat, key-namespaced, content-addressed object key. */
  objectKey: string;
  /** Full SHA-256 hex digest of canonical session JSON plaintext. */
  contentHash: string;
  /** Session updatedAt timestamp (ms). */
  updatedAt: number;
}

export interface RetiredShardEntryV1 {
  objectKey: string;
  retiredAt: number;
}

export interface AiSessionShardManifestV1 {
  version: 1;
  mode: 'sharded';
  /** Base64-encoded 256-bit AES-GCM Data Encryption Key (envelope-encrypted inside SyncPayload). */
  dek: string;
  /** Map of AISession.id -> shard descriptor. */
  entries: Record<string, AiSessionShardEntryV1>;
  /** Superseded shard keys awaiting retention-window expiry before safe GC. */
  retiredShards?: RetiredShardEntryV1[];
}

// Accepts key-namespaced v1 keys (8-hex keyId + 16-hex idHash + 16-hex contentHash)
// as well as legacy 2-segment keys for backward-compatible reads.
const SAFE_SHARD_OBJECT_KEY_RE =
  /^netcatty-shard-(?:[a-f0-9]{8}-)?[a-f0-9]{16}-[a-f0-9]{16}\.enc$/;
const SHA256_HEX_RE = /^[a-f0-9]{64}$/;

export function isSafeShardObjectKey(key: unknown): key is string {
  return typeof key === 'string' && SAFE_SHARD_OBJECT_KEY_RE.test(key);
}

export function buildShardObjectKey(
  keyIdHex: string,
  idHashHex: string,
  contentHashHex: string,
): string {
  const keyPart = keyIdHex.toLowerCase().slice(0, 8);
  const idPart = idHashHex.toLowerCase().slice(0, 16);
  const contentPart = contentHashHex.toLowerCase().slice(0, 16);
  const key = `netcatty-shard-${keyPart}-${idPart}-${contentPart}.enc`;
  if (!/^netcatty-shard-[a-f0-9]{8}-[a-f0-9]{16}-[a-f0-9]{16}\.enc$/.test(key)) {
    throw new Error(`Invalid shard object key derived from hashes: ${key}`);
  }
  return key;
}

/**
 * Deterministic JSON serialization for hashing so identical sessions produce
 * identical SHA-256 digests across devices and key insertion orders.
 */
function canonicalizeValue(value: unknown): unknown {
  if (value === null || typeof value !== 'object') return value;
  if (Array.isArray(value)) return value.map(canonicalizeValue);
  const obj = value as Record<string, unknown>;
  const sorted: Record<string, unknown> = {};
  for (const key of Object.keys(obj).sort()) {
    const v = obj[key];
    if (v !== undefined) {
      sorted[key] = canonicalizeValue(v);
    }
  }
  return sorted;
}

export function canonicalizeSessionForHash(session: AISession): string {
  return JSON.stringify(canonicalizeValue(session));
}

export function validateShardManifest(value: unknown): AiSessionShardManifestV1 | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const candidate = value as Partial<AiSessionShardManifestV1>;
  if (candidate.version !== 1 || candidate.mode !== 'sharded') return null;
  if (typeof candidate.dek !== 'string' || candidate.dek.length < 32) return null;
  if (!candidate.entries || typeof candidate.entries !== 'object' || Array.isArray(candidate.entries)) {
    return null;
  }

  const normalizedEntries: Record<string, AiSessionShardEntryV1> = {};
  for (const [id, rawEntry] of Object.entries(candidate.entries)) {
    if (!rawEntry || typeof rawEntry !== 'object' || Array.isArray(rawEntry)) return null;
    const entry = rawEntry as Partial<AiSessionShardEntryV1>;
    if (entry.id !== id) return null;
    if (!isSafeShardObjectKey(entry.objectKey)) return null;
    if (typeof entry.contentHash !== 'string' || !SHA256_HEX_RE.test(entry.contentHash)) return null;
    if (typeof entry.updatedAt !== 'number' || !Number.isFinite(entry.updatedAt)) return null;
    normalizedEntries[id] = {
      id,
      objectKey: entry.objectKey,
      contentHash: entry.contentHash,
      updatedAt: entry.updatedAt,
    };
  }

  let normalizedRetired: RetiredShardEntryV1[] | undefined;
  if (candidate.retiredShards !== undefined) {
    if (!Array.isArray(candidate.retiredShards)) return null;
    normalizedRetired = [];
    for (const raw of candidate.retiredShards) {
      if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
      const item = raw as Partial<RetiredShardEntryV1>;
      if (!isSafeShardObjectKey(item.objectKey)) return null;
      if (typeof item.retiredAt !== 'number' || !Number.isFinite(item.retiredAt)) return null;
      normalizedRetired.push({ objectKey: item.objectKey, retiredAt: item.retiredAt });
    }
  }

  return {
    version: 1,
    mode: 'sharded',
    dek: candidate.dek,
    entries: normalizedEntries,
    ...(normalizedRetired && normalizedRetired.length > 0 ? { retiredShards: normalizedRetired } : {}),
  };
}

export interface ShardedUploadItem {
  id: string;
  objectKey: string;
  contentHash: string;
  session: AISession;
}

export interface ShardedUploadPlan {
  toUpload: ShardedUploadItem[];
  reusedKeys: string[];
  /** Keys past the retention window that are safe to delete after commit verification. */
  eligibleKeysToGc: string[];
  /** Keys still within the retention window to retain in the manifest. */
  nextRetiredShards: RetiredShardEntryV1[];
  nextEntries: Record<string, AiSessionShardEntryV1>;
}

/**
 * Plan an incremental sharded upload against the provider's previous manifest.
 * Unchanged sessions (same id + contentHash + key-namespaced objectKey) are
 * reused without re-uploading. Superseded keys enter `retiredShards` and are
 * only returned in `eligibleKeysToGc` once their retention window has elapsed.
 */
export function planShardedUpload(
  sessions: readonly AISession[],
  hashesById: ReadonlyMap<string, { idHash: string; contentHash: string }>,
  keyIdHex: string,
  previousManifest: AiSessionShardManifestV1 | null | undefined,
  now = Date.now(),
  retentionMs = SHARD_GC_RETENTION_MS,
): ShardedUploadPlan {
  const prevEntries = previousManifest?.entries ?? {};
  const toUpload: ShardedUploadItem[] = [];
  const reusedKeys: string[] = [];
  const nextEntries: Record<string, AiSessionShardEntryV1> = {};
  const activeObjectKeys = new Set<string>();

  for (const session of sessions) {
    const hashes = hashesById.get(session.id);
    if (!hashes) {
      throw new Error(`Missing content hash for AI session ${session.id}`);
    }
    const objectKey = buildShardObjectKey(keyIdHex, hashes.idHash, hashes.contentHash);
    const prev = prevEntries[session.id];
    const nextEntry: AiSessionShardEntryV1 = {
      id: session.id,
      objectKey,
      contentHash: hashes.contentHash,
      updatedAt: session.updatedAt,
    };
    nextEntries[session.id] = nextEntry;
    activeObjectKeys.add(objectKey);

    if (prev && prev.contentHash === hashes.contentHash && prev.objectKey === objectKey) {
      reusedKeys.push(objectKey);
    } else {
      toUpload.push({
        id: session.id,
        objectKey,
        contentHash: hashes.contentHash,
        session,
      });
    }
  }

  const retiredMap = new Map<string, number>();
  for (const existing of previousManifest?.retiredShards ?? []) {
    if (!activeObjectKeys.has(existing.objectKey) && isSafeShardObjectKey(existing.objectKey)) {
      const prevTime = retiredMap.get(existing.objectKey);
      retiredMap.set(
        existing.objectKey,
        prevTime != null ? Math.min(prevTime, existing.retiredAt) : existing.retiredAt,
      );
    }
  }
  for (const prev of Object.values(prevEntries)) {
    if (!activeObjectKeys.has(prev.objectKey) && isSafeShardObjectKey(prev.objectKey)) {
      if (!retiredMap.has(prev.objectKey)) {
        retiredMap.set(prev.objectKey, now);
      }
    }
  }

  const eligibleKeysToGc: string[] = [];
  const nextRetiredShards: RetiredShardEntryV1[] = [];
  for (const [objectKey, retiredAt] of retiredMap.entries()) {
    if (now - retiredAt >= retentionMs) {
      eligibleKeysToGc.push(objectKey);
    } else {
      nextRetiredShards.push({ objectKey, retiredAt });
    }
  }

  return {
    toUpload,
    reusedKeys,
    eligibleKeysToGc,
    nextRetiredShards,
    nextEntries,
  };
}

export interface ShardedDownloadPlan {
  reusedFromLocal: AISession[];
  toDownload: AiSessionShardEntryV1[];
}

/**
 * Plan an incremental sharded download. Any session already present locally
 * with the exact same SHA-256 contentHash is reused without a network read,
 * unless `skipLocalReuse` is set (e.g. during post-upload verification).
 */
export function planShardedDownload(
  remoteManifest: AiSessionShardManifestV1,
  localSessionsById: ReadonlyMap<string, AISession>,
  localHashesById: ReadonlyMap<string, string>,
  options: { skipLocalReuse?: boolean } = {},
): ShardedDownloadPlan {
  const reusedFromLocal: AISession[] = [];
  const toDownload: AiSessionShardEntryV1[] = [];

  for (const entry of Object.values(remoteManifest.entries)) {
    if (!options.skipLocalReuse) {
      const localSession = localSessionsById.get(entry.id);
      const localHash = localHashesById.get(entry.id);
      if (localSession && localHash === entry.contentHash) {
        reusedFromLocal.push(localSession);
        continue;
      }
    }
    toDownload.push(entry);
  }

  return { reusedFromLocal, toDownload };
}
