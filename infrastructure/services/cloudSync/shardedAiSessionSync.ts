/**
 * Sharded Incremental AI Session Sync Runtime
 *
 * Implements envelope-encrypted, key-namespaced, content-addressed shard
 * upload/download with:
 * - AES-256-GCM + gzip compression per shard
 * - DEK fingerprint (`keyId`) namespacing to prevent cross-device DEK collision
 * - Post-decryption SHA-256 contentHash verification
 * - Bounded concurrency
 * - Strict fail-closed behavior on missing or corrupted shards
 * - Retention-window garbage collection (24h) to protect concurrent writers
 */

import type { AISession } from '../../ai/types';
import type { SyncPayload } from '../../../domain/sync';
import {
  SHARD_GC_RETENTION_MS,
  canonicalizeSessionForHash,
  planShardedDownload,
  planShardedUpload,
  validateShardManifest,
  type AiSessionShardManifestV1,
  type AiSessionSyncStorageMode,
} from '../../../domain/syncShards';
import type { CloudAdapter } from '../adapters';
import {
  decryptSyncRecordBytes,
  encryptSyncRecordBytes,
} from './encryptedLocalStorage';

const SHARD_CONCURRENCY = 4;

function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
}

function bytesToHex(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.byteLength; i += 1) {
    out += bytes[i].toString(16).padStart(2, '0');
  }
  return out;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = '';
  for (let i = 0; i < bytes.byteLength; i += 1) {
    binary += String.fromCharCode(bytes[i]);
  }
  return btoa(binary);
}

function base64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

async function sha256HexBytes(data: Uint8Array): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', toArrayBuffer(data));
  return bytesToHex(new Uint8Array(digest));
}

async function sha256Hex(text: string): Promise<string> {
  return sha256HexBytes(new TextEncoder().encode(text));
}

export async function computeSessionContentHash(session: AISession): Promise<string> {
  return sha256Hex(canonicalizeSessionForHash(session));
}

export async function computeSessionIdHash(sessionId: string): Promise<string> {
  return sha256Hex(sessionId);
}

export async function computeShardKeyId(dekBase64: string): Promise<string> {
  const raw = base64ToBytes(dekBase64);
  const hash = await sha256HexBytes(raw);
  return hash.slice(0, 8);
}

export function generateShardDekBase64(): string {
  const raw = crypto.getRandomValues(new Uint8Array(32));
  return bytesToBase64(raw);
}

export async function importShardDek(dekBase64: string): Promise<CryptoKey> {
  const raw = base64ToBytes(dekBase64);
  if (raw.byteLength !== 32) {
    throw new Error('Invalid shard encryption key length');
  }
  return crypto.subtle.importKey(
    'raw',
    toArrayBuffer(raw),
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt'],
  );
}

export async function encryptSessionShard(
  session: AISession,
  dekKey: CryptoKey,
): Promise<Uint8Array> {
  return encryptSyncRecordBytes(session, dekKey);
}

export async function decryptAndVerifySessionShard(
  bytes: Uint8Array,
  dekKey: CryptoKey,
  expectedId: string,
  expectedContentHash: string,
): Promise<AISession> {
  const session = await decryptSyncRecordBytes<AISession>(bytes, dekKey);
  if (!session || typeof session !== 'object' || session.id !== expectedId) {
    throw new Error(`Shard payload identity mismatch for session ${expectedId}`);
  }
  const actualHash = await computeSessionContentHash(session);
  if (actualHash !== expectedContentHash) {
    throw new Error(
      `Shard integrity check failed for session ${expectedId} (expected ${expectedContentHash.slice(0, 12)}, got ${actualHash.slice(0, 12)})`,
    );
  }
  return session;
}

async function runWithConcurrency<T, R>(
  items: readonly T[],
  concurrency: number,
  worker: (item: T) => Promise<R>,
): Promise<R[]> {
  const results = new Array<R>(items.length);
  let nextIndex = 0;

  const runWorker = async () => {
    while (nextIndex < items.length) {
      const idx = nextIndex;
      nextIndex += 1;
      results[idx] = await worker(items[idx]);
    }
  };

  const workers = Array.from(
    { length: Math.min(Math.max(1, concurrency), items.length) },
    () => runWorker(),
  );
  await Promise.all(workers);
  return results;
}

export function adapterSupportsShards(adapter: CloudAdapter | null | undefined): boolean {
  return Boolean(
    adapter?.supportsShardedObjects
    && typeof adapter.readShardObject === 'function'
    && typeof adapter.writeShardObject === 'function'
    && typeof adapter.deleteShardObject === 'function',
  );
}

/**
 * Hydrate a downloaded SyncPayload whose AI sessions are stored in shards.
 * - If `payload.aiSessionShards` is absent, returns `payload` unchanged (v2 single-file compatibility).
 * - If present, validates manifest, optionally reuses unchanged local sessions by SHA-256,
 *   downloads missing/updated shards, verifies AES-GCM + SHA-256, and fails
 *   closed if any shard is missing or corrupted.
 * - Pass `skipLocalReuse: true` during post-upload verification so every shard
 *   referenced by the committed manifest is actually read and decrypted from remote.
 */
export async function hydrateShardedAiSessionsFromRemote(
  adapter: CloudAdapter,
  remotePayload: SyncPayload,
  localSessions: readonly AISession[] = [],
  options?: { signal?: AbortSignal; skipLocalReuse?: boolean },
): Promise<SyncPayload> {
  if (!remotePayload.aiSessionShards) {
    return remotePayload;
  }

  const manifest = validateShardManifest(remotePayload.aiSessionShards);
  if (!manifest) {
    throw new Error('Remote AI session shard manifest is invalid or corrupted');
  }

  if (!adapterSupportsShards(adapter)) {
    throw new Error('Remote sync uses sharded AI sessions, but this provider adapter does not support shard reads');
  }

  const dekKey = await importShardDek(manifest.dek);
  const localById = new Map<string, AISession>();
  const localHashes = new Map<string, string>();
  if (!options?.skipLocalReuse) {
    for (const session of localSessions) {
      localById.set(session.id, session);
    }

    // Only hash local sessions whose IDs appear in the remote manifest.
    const idsToHash = Object.keys(manifest.entries).filter((id) => localById.has(id));
    await runWithConcurrency(idsToHash, SHARD_CONCURRENCY, async (id) => {
      const session = localById.get(id)!;
      localHashes.set(id, await computeSessionContentHash(session));
    });
  }

  const plan = planShardedDownload(manifest, localById, localHashes, {
    skipLocalReuse: options?.skipLocalReuse,
  });
  const downloaded = await runWithConcurrency(plan.toDownload, SHARD_CONCURRENCY, async (entry) => {
    const bytes = await adapter.readShardObject!(entry.objectKey, { signal: options?.signal });
    if (!bytes || bytes.byteLength === 0) {
      throw new Error(
        `Missing AI session shard "${entry.objectKey}" for session ${entry.id}; aborting sync to prevent data loss`,
      );
    }
    return decryptAndVerifySessionShard(bytes, dekKey, entry.id, entry.contentHash);
  });

  const hydratedSessions = [...plan.reusedFromLocal, ...downloaded];
  return {
    ...remotePayload,
    aiSessions: hydratedSessions,
  };
}

export interface PreparedShardedUpload {
  payloadForVault: SyncPayload;
  /** Superseded shard keys whose retention window has expired and can be safely swept. */
  staleKeysToGc: string[];
  uploadedShardCount: number;
  reusedShardCount: number;
}

/**
 * Prepare an outgoing SyncPayload for upload.
 * - When sharded mode is active (explicitly chosen OR remote already uses shards)
 *   and the adapter supports multi-object shards:
 *   1. Namespaces shard keys with the DEK fingerprint (`keyId`) so concurrent
 *      initial migrations with distinct DEKs never collide.
 *   2. Uploads only new/changed immutable shard objects first (Phase 1).
 *   3. Returns a lightweight core vault payload containing `aiSessionShards`
 *      (including `retiredShards` still within the 24h retention window) without
 *      inline `aiSessions` (Phase 2).
 *   4. Returns only retention-expired keys in `staleKeysToGc` for post-verification GC (Phase 3).
 */
export async function prepareShardedOutgoingPayload(
  adapter: CloudAdapter,
  outgoingPayload: SyncPayload,
  previousManifest: AiSessionShardManifestV1 | null | undefined,
  preferredMode: AiSessionSyncStorageMode,
  options?: { signal?: AbortSignal; now?: number; retentionMs?: number },
): Promise<PreparedShardedUpload> {
  const sessions = outgoingPayload.aiSessions;
  const shouldUseShards = Array.isArray(sessions)
    && adapterSupportsShards(adapter)
    && (preferredMode === 'sharded' || Boolean(previousManifest));

  if (!shouldUseShards || !Array.isArray(sessions)) {
    const { aiSessionShards: _omitted, ...legacyPayload } = outgoingPayload;
    void _omitted;
    return {
      payloadForVault: legacyPayload,
      staleKeysToGc: [],
      uploadedShardCount: 0,
      reusedShardCount: 0,
    };
  }

  const dekBase64 = previousManifest?.dek || generateShardDekBase64();
  const [dekKey, keyId] = await Promise.all([
    importShardDek(dekBase64),
    computeShardKeyId(dekBase64),
  ]);

  const hashesById = new Map<string, { idHash: string; contentHash: string }>();
  await runWithConcurrency(sessions, SHARD_CONCURRENCY, async (session) => {
    const [idHash, contentHash] = await Promise.all([
      computeSessionIdHash(session.id),
      computeSessionContentHash(session),
    ]);
    hashesById.set(session.id, { idHash, contentHash });
  });

  const plan = planShardedUpload(
    sessions,
    hashesById,
    keyId,
    previousManifest,
    options?.now ?? Date.now(),
    options?.retentionMs ?? SHARD_GC_RETENTION_MS,
  );

  // Phase 1: Upload all new/changed immutable shards BEFORE committing the core vault.
  await runWithConcurrency(plan.toUpload, SHARD_CONCURRENCY, async (item) => {
    const encrypted = await encryptSessionShard(item.session, dekKey);
    await adapter.writeShardObject!(item.objectKey, encrypted, { signal: options?.signal });
  });

  const nextManifest: AiSessionShardManifestV1 = {
    version: 1,
    mode: 'sharded',
    dek: dekBase64,
    entries: plan.nextEntries,
    ...(plan.nextRetiredShards.length > 0 ? { retiredShards: plan.nextRetiredShards } : {}),
  };

  const { aiSessions: _inlineSessions, ...corePayload } = outgoingPayload;
  void _inlineSessions;

  return {
    payloadForVault: {
      ...corePayload,
      aiSessionShards: nextManifest,
    },
    staleKeysToGc: plan.eligibleKeysToGc,
    uploadedShardCount: plan.toUpload.length,
    reusedShardCount: plan.reusedKeys.length,
  };
}

/**
 * Phase 3: Best-effort garbage collection of retention-expired shard objects
 * AFTER the new manifest has been durably verified on the remote provider.
 */
export async function cleanupStaleShardsBestEffort(
  adapter: CloudAdapter,
  staleKeys: readonly string[],
  options?: { signal?: AbortSignal },
): Promise<void> {
  if (staleKeys.length === 0 || !adapterSupportsShards(adapter)) return;
  await runWithConcurrency(staleKeys, SHARD_CONCURRENCY, async (key) => {
    try {
      await adapter.deleteShardObject!(key, { signal: options?.signal });
    } catch {
      // Best-effort GC only; orphaned shards are harmless and can be swept later.
    }
  });
}
