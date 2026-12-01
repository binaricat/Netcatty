/**
 * Sharded Incremental AI Session Sync (Domain Types & Pure Planner)
 *
 * Stores large, frequently-mutated AI chat sessions as content-addressed,
 * immutable encrypted shard objects referenced by a lightweight manifest
 * inside `netcatty-vault.json`.
 *
 * Safety invariants:
 * - Content-addressed immutable keys (`netcatty-shard-<idHash>-<contentHash>.enc`)
 *   avoid in-place overwrites and non-truncating WebDAV server corruption.
 * - Strict key format validation prevents path traversal or directory quirks.
 * - Two-phase commit: upload new shards first, then commit manifest in the
 *   core vault; obsolete shards are garbage-collected only after commit.
 * - Fail-closed reads: any missing or hash-mismatched shard aborts the cycle
 *   instead of treating the session as deleted.
 */

import type { AISession } from '../infrastructure/ai/types';

export type AiSessionSyncStorageMode = 'legacy' | 'sharded';

export interface AiSessionShardEntryV1 {
  /** Original AISession.id */
  id: string;
  /** Flat, content-addressed object key (e.g. `netcatty-shard-<16hex>-<16hex>.enc`). */
  objectKey: string;
  /** Full SHA-256 hex digest of canonical session JSON plaintext. */
  contentHash: string;
  /** Session updatedAt timestamp (ms). */
  updatedAt: number;
}

export interface AiSessionShardManifestV1 {
  version: 1;
  mode: 'sharded';
  /** Base64-encoded 256-bit AES-GCM Data Encryption Key (envelope-encrypted inside SyncPayload). */
  dek: string;
  /** Map of AISession.id -> shard descriptor. */
  entries: Record<string, AiSessionShardEntryV1>;
}

const SAFE_SHARD_OBJECT_KEY_RE = /^netcatty-shard-[a-f0-9]{16}-[a-f0-9]{16}\.enc$/;
const SHA256_HEX_RE = /^[a-f0-9]{64}$/;

export function isSafeShardObjectKey(key: unknown): key is string {
  return typeof key === 'string' && SAFE_SHARD_OBJECT_KEY_RE.test(key);
}

export function buildShardObjectKey(idHashHex: string, contentHashHex: string): string {
  const idPart = idHashHex.toLowerCase().slice(0, 16);
  const contentPart = contentHashHex.toLowerCase().slice(0, 16);
  const key = `netcatty-shard-${idPart}-${contentPart}.enc`;
  if (!SAFE_SHARD_OBJECT_KEY_RE.test(key)) {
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

  return {
    version: 1,
    mode: 'sharded',
    dek: candidate.dek,
    entries: normalizedEntries,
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
  staleKeysToGc: string[];
  nextEntries: Record<string, AiSessionShardEntryV1>;
}

/**
 * Plan an incremental sharded upload against the provider's previous manifest.
 * Unchanged sessions (same id + contentHash + objectKey) are reused without
 * re-uploading. Modified or deleted sessions schedule their old keys for
 * post-commit garbage collection.
 */
export function planShardedUpload(
  sessions: readonly AISession[],
  hashesById: ReadonlyMap<string, { idHash: string; contentHash: string }>,
  previousManifest: AiSessionShardManifestV1 | null | undefined,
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
    const objectKey = buildShardObjectKey(hashes.idHash, hashes.contentHash);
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

  const staleKeysToGc: string[] = [];
  for (const prev of Object.values(prevEntries)) {
    if (!activeObjectKeys.has(prev.objectKey) && isSafeShardObjectKey(prev.objectKey)) {
      staleKeysToGc.push(prev.objectKey);
    }
  }

  return {
    toUpload,
    reusedKeys,
    staleKeysToGc,
    nextEntries,
  };
}

export interface ShardedDownloadPlan {
  reusedFromLocal: AISession[];
  toDownload: AiSessionShardEntryV1[];
}

/**
 * Plan an incremental sharded download. Any session already present locally
 * with the exact same SHA-256 contentHash is reused without a network read.
 */
export function planShardedDownload(
  remoteManifest: AiSessionShardManifestV1,
  localSessionsById: ReadonlyMap<string, AISession>,
  localHashesById: ReadonlyMap<string, string>,
): ShardedDownloadPlan {
  const reusedFromLocal: AISession[] = [];
  const toDownload: AiSessionShardEntryV1[] = [];

  for (const entry of Object.values(remoteManifest.entries)) {
    const localSession = localSessionsById.get(entry.id);
    const localHash = localHashesById.get(entry.id);
    if (localSession && localHash === entry.contentHash) {
      reusedFromLocal.push(localSession);
    } else {
      toDownload.push(entry);
    }
  }

  return { reusedFromLocal, toDownload };
}
