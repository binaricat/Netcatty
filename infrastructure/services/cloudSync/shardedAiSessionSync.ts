/**
 * Recovery-safe, content-addressed sharded incremental AI session sync.
 *
 * Design invariants (addressing two-device restore and legacy downgrade):
 * 1. Immutable content-addressed shards (`ai-shards/<sha256>.json`):
 *    Shards are named by the SHA-256 of the canonical synced session JSON and
 *    are NEVER auto-deleted during sync. This structurally eliminates the
 *    two-device race where Device A restores a conversation from backup while
 *    Device B's cleanup deletes its shard.
 * 2. Self-healing upload before manifest publish:
 *    Before uploading a core vault that references `contentHash`, the uploader
 *    ensures the shard exists on the target provider (via in-memory confirmed
 *    cache or `shardExists` probe) and re-uploads from local data if missing.
 * 3. Local-cache incremental hydration:
 *    On download, sessions whose `contentHash` already matches a local session
 *    are reused with 0 network requests; only missing/changed shards are
 *    fetched, decrypted, and integrity-checked against `contentHash`.
 * 4. Legacy compatibility:
 *    Only used for convergent sync v2+ on shard-capable providers (S3/WebDAV).
 *    Legacy sync and convergent downgrade always write inline `aiSessions`
 *    with `aiSessionShards: undefined`, so older clients read standard vaults.
 */

import type {
  AiSessionShardEntry,
  AiSessionShardManifest,
  SyncPayload,
  SyncedFile,
} from '../../../domain/sync';
import type { AISession } from '../../ai/types';
import { EncryptionService } from '../EncryptionService';
import type { CloudAdapter } from '../adapters';

const textEncoder = new TextEncoder();

export interface ShardTransferStats {
  uploadedShards: number;
  reusedShards: number;
  downloadedShards: number;
  localCacheHits: number;
}

/**
 * Check whether an adapter exposes immutable content-addressed shard storage
 * (S3 and WebDAV).
 */
export function supportsShardStorage(adapter: CloudAdapter | undefined | null): boolean {
  return Boolean(
    adapter &&
      typeof adapter.shardExists === 'function' &&
      typeof adapter.putShard === 'function' &&
      typeof adapter.getShard === 'function',
  );
}

/**
 * Deterministic JSON serialization (sorted object keys) so two devices with
 * identical session state compute the exact same SHA-256 content hash.
 */
function canonicalizeJson(value: unknown): string {
  if (value === null || typeof value !== 'object') {
    return JSON.stringify(value);
  }
  if (Array.isArray(value)) {
    return `[${value.map((item) => canonicalizeJson(item)).join(',')}]`;
  }
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj)
    .filter((k) => obj[k] !== undefined)
    .sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${canonicalizeJson(obj[k])}`).join(',')}}`;
}

/**
 * Compute lowercase 64-char hex SHA-256 hash of a session's canonical JSON.
 */
export async function computeSessionContentHash(session: AISession): Promise<{
  contentHash: string;
  byteSize: number;
}> {
  const canonical = canonicalizeJson(session);
  const bytes = textEncoder.encode(canonical);
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  const hex = Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
  return { contentHash: hex, byteSize: bytes.byteLength };
}

/**
 * Prepare a convergent v2 SyncPayload for upload to a shard-capable provider.
 *
 * Ensures every session shard exists on `adapter` (probing via `shardExists`
 * when not yet confirmed in `confirmedHashes`, and re-uploading from local
 * data whenever missing) BEFORE returning the slimmed core vault payload that
 * replaces inline `aiSessions` with `aiSessionShards`.
 */
export async function prepareShardedSyncPayload(params: {
  adapter: CloudAdapter;
  payload: SyncPayload;
  masterPassword: string;
  deviceId: string;
  deviceName: string;
  appVersion: string;
  confirmedHashes: Set<string>;
}): Promise<{
  outgoingPayload: SyncPayload;
  uploadedShards: number;
  reusedShards: number;
}> {
  const {
    adapter,
    payload,
    masterPassword,
    deviceId,
    deviceName,
    appVersion,
    confirmedHashes,
  } = params;

  if (!supportsShardStorage(adapter) || !Array.isArray(payload.aiSessions) || payload.aiSessions.length === 0) {
    const cleanPayload: SyncPayload = { ...payload };
    delete cleanPayload.aiSessionShards;
    return { outgoingPayload: cleanPayload, uploadedShards: 0, reusedShards: 0 };
  }

  let uploadedShards = 0;
  let reusedShards = 0;
  const entries: AiSessionShardEntry[] = [];

  for (const session of payload.aiSessions) {
    const { contentHash, byteSize } = await computeSessionContentHash(session);
    entries.push({
      sessionId: session.id,
      contentHash,
      updatedAt: session.updatedAt,
      byteSize,
    });

    if (confirmedHashes.has(contentHash)) {
      reusedShards += 1;
      continue;
    }

    const existsRemotely = await adapter.shardExists!(contentHash);
    if (existsRemotely) {
      confirmedHashes.add(contentHash);
      reusedShards += 1;
      continue;
    }

    // Shard missing remotely (new edit, restored from local backup, or
    // externally deleted) — encrypt and upload it before publishing manifest.
    const shardPayload: SyncPayload = {
      hosts: [],
      keys: [],
      identities: [],
      snippets: [],
      customGroups: [],
      portForwardingRules: [],
      knownHosts: [],
      aiSessions: [session],
      syncedAt: payload.syncedAt,
    };
    const encryptedShard: SyncedFile = await EncryptionService.encryptPayload(
      shardPayload,
      masterPassword,
      deviceId,
      deviceName,
      appVersion,
      0,
    );
    await adapter.putShard!(contentHash, encryptedShard);
    confirmedHashes.add(contentHash);
    uploadedShards += 1;
  }

  const manifest: AiSessionShardManifest = {
    version: 1,
    entries,
  };
  const outgoingPayload: SyncPayload = {
    ...payload,
    aiSessions: undefined,
    aiSessionShards: manifest,
  };

  return { outgoingPayload, uploadedShards, reusedShards };
}

/**
 * Hydrate a downloaded SyncPayload that uses `aiSessionShards` back into an
 * in-memory SyncPayload with full inline `aiSessions` (and `aiSessionShards`
 * stripped).
 *
 * Reuses matching local sessions by `contentHash` to avoid redundant shard
 * downloads, and verifies every downloaded shard's SHA-256 against its manifest
 * hash. Fails closed if any referenced shard is missing or corrupt.
 */
export async function hydrateShardedSyncPayload(params: {
  adapter: CloudAdapter;
  payload: SyncPayload;
  masterPassword: string;
  localSessions?: AISession[];
  confirmedHashes?: Set<string>;
}): Promise<{
  payload: SyncPayload;
  downloadedShards: number;
  localCacheHits: number;
}> {
  const { adapter, payload, masterPassword, localSessions, confirmedHashes } = params;
  const manifest = payload.aiSessionShards;
  if (!manifest || manifest.version !== 1 || !Array.isArray(manifest.entries)) {
    return { payload, downloadedShards: 0, localCacheHits: 0 };
  }

  // Index local sessions by contentHash for zero-network reuse.
  const localByHash = new Map<string, AISession>();
  if (Array.isArray(localSessions) && localSessions.length > 0) {
    for (const session of localSessions) {
      const { contentHash } = await computeSessionContentHash(session);
      localByHash.set(contentHash, session);
    }
  }

  let downloadedShards = 0;
  let localCacheHits = 0;
  const hydratedSessions: AISession[] = [];

  for (const entry of manifest.entries) {
    const cached = localByHash.get(entry.contentHash);
    if (cached && cached.id === entry.sessionId) {
      hydratedSessions.push(cached);
      localCacheHits += 1;
      continue;
    }

    if (!supportsShardStorage(adapter)) {
      throw new Error(
        `Remote vault references AI session shard ${entry.contentHash} but provider does not support shard reads`,
      );
    }

    const shardFile = await adapter.getShard!(entry.contentHash);
    if (!shardFile) {
      throw new Error(
        `Missing remote AI session shard ${entry.contentHash} for session ${entry.sessionId}`,
      );
    }

    const decrypted = await EncryptionService.decryptPayload(shardFile, masterPassword);
    const session = decrypted.aiSessions?.[0];
    if (!session) {
      throw new Error(
        `Remote AI session shard ${entry.contentHash} did not contain a session payload`,
      );
    }

    const { contentHash: actualHash } = await computeSessionContentHash(session);
    if (actualHash !== entry.contentHash) {
      throw new Error(
        `Remote AI session shard ${entry.contentHash} failed integrity verification (got ${actualHash})`,
      );
    }

    confirmedHashes?.add(entry.contentHash);
    hydratedSessions.push(session);
    downloadedShards += 1;
  }

  const hydratedPayload: SyncPayload = {
    ...payload,
    aiSessions: hydratedSessions,
  };
  delete hydratedPayload.aiSessionShards;

  return {
    payload: hydratedPayload,
    downloadedShards,
    localCacheHits,
  };
}
