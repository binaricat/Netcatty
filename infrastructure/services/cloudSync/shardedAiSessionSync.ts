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

import {
  SYNC_CONSTANTS,
  type AiSessionShardEntry,
  type AiSessionShardManifest,
  type SyncPayload,
  type SyncedFile,
} from '../../../domain/sync';
import type { AISession } from '../../ai/types';
import { EncryptionService } from '../EncryptionService';
import type { CloudAdapter } from '../adapters';

const textEncoder = new TextEncoder();
const SHARD_PROBE_CONCURRENCY = 6;
const SHARD_KEY_DERIVATION_SALT = textEncoder.encode('netcatty-ai-shard-key-v1');
let stretchedKeyCacheGeneration = 0;
let cachedStretchedKeyFingerprint: {
  passwordDigest: string;
  promise: Promise<string>;
} | null = null;

/**
 * Clear the in-memory stretched shard-key fingerprint cache.
 * Must be called whenever the vault is locked or the master password changes
 * so no key-derivation state outlives the unlocked vault lifecycle.
 */
export function clearStretchedKeyFingerprintCache(): void {
  stretchedKeyCacheGeneration += 1;
  cachedStretchedKeyFingerprint = null;
}

/** @internal Visible for tests verifying lock/rotation cleanup. */
export function hasCachedStretchedKeyFingerprint(): boolean {
  return cachedStretchedKeyFingerprint !== null;
}

async function sha256Hex(input: string): Promise<string> {
  const bytes = textEncoder.encode(input);
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

/**
 * Derive a PBKDF2-stretched key fingerprint from the master password so
 * knowing a session's plaintext (`contentHash`) and remote shard object name
 * cannot be used for fast offline brute-force of the master password.
 */
async function deriveStretchedKeyFingerprint(masterPassword: string): Promise<string> {
  // Capture the invalidation generation before the first await so a lock or
  // master-key rotation racing with sha256Hex cannot have its cleared cache
  // repopulated by this stale derivation.
  const cacheGeneration = stretchedKeyCacheGeneration;
  // Key the single-slot cache by a digest rather than retaining the raw master
  // password string in module scope, and invalidate it on lock / key rotation.
  const passwordDigest = await sha256Hex(masterPassword);
  if (
    cacheGeneration === stretchedKeyCacheGeneration &&
    cachedStretchedKeyFingerprint?.passwordDigest === passwordDigest
  ) {
    return cachedStretchedKeyFingerprint.promise;
  }
  const promise = (async () => {
    const keyMaterial = await crypto.subtle.importKey(
      'raw',
      textEncoder.encode(masterPassword),
      'PBKDF2',
      false,
      ['deriveBits'],
    );
    const bits = await crypto.subtle.deriveBits(
      {
        name: 'PBKDF2',
        salt: SHARD_KEY_DERIVATION_SALT,
        iterations: SYNC_CONSTANTS.PBKDF2_ITERATIONS,
        hash: 'SHA-256',
      },
      keyMaterial,
      256,
    );
    return Array.from(new Uint8Array(bits))
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
  })();
  if (cacheGeneration === stretchedKeyCacheGeneration) {
    cachedStretchedKeyFingerprint = { passwordDigest, promise };
  }
  try {
    return await promise;
  } catch (error) {
    if (cachedStretchedKeyFingerprint?.promise === promise) {
      cachedStretchedKeyFingerprint = null;
    }
    throw error;
  }
}

/**
 * Derive an encryption-key-scoped shard object key so rotating the master
 * password never reuses an existing shard encrypted under a prior password.
 */
export async function computeScopedShardKey(
  masterPassword: string,
  contentHash: string,
): Promise<string> {
  const keyFingerprint = await deriveStretchedKeyFingerprint(masterPassword);
  return sha256Hex(`${keyFingerprint}:${contentHash}`);
}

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
  assertSecurityGeneration?: () => void;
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
    assertSecurityGeneration,
  } = params;

  if (!supportsShardStorage(adapter) || !Array.isArray(payload.aiSessions) || payload.aiSessions.length === 0) {
    const cleanPayload: SyncPayload = { ...payload };
    delete cleanPayload.aiSessionShards;
    return { outgoingPayload: cleanPayload, uploadedShards: 0, reusedShards: 0 };
  }

  let uploadedShards = 0;
  let reusedShards = 0;
  const entries: AiSessionShardEntry[] = [];
  // Deduplicate within a single sync publish only -- always revalidate against
  // the remote provider on every sync so externally deleted shards are healed.
  const verifiedThisCycle = new Set<string>();
  assertSecurityGeneration?.();
  const keyFingerprint = await deriveStretchedKeyFingerprint(masterPassword);
  assertSecurityGeneration?.();

  const preparedItems = await Promise.all(
    payload.aiSessions.map(async (session) => {
      const { contentHash, byteSize } = await computeSessionContentHash(session);
      const shardKey = await sha256Hex(`${keyFingerprint}:${contentHash}`);
      return { session, contentHash, shardKey, byteSize };
    }),
  );

  for (const item of preparedItems) {
    entries.push({
      sessionId: item.session.id,
      contentHash: item.contentHash,
      shardKey: item.shardKey,
      updatedAt: item.session.updatedAt,
      byteSize: item.byteSize,
    });
  }

  // Bounded-concurrency probe & upload so large vaults stay fast without
  // overwhelming S3/WebDAV connections.
  let nextIdx = 0;
  const workerCount = Math.min(SHARD_PROBE_CONCURRENCY, preparedItems.length);
  await Promise.all(
    Array.from({ length: workerCount }, async () => {
      while (nextIdx < preparedItems.length) {
        const current = preparedItems[nextIdx];
        nextIdx += 1;
        if (verifiedThisCycle.has(current.shardKey)) {
          reusedShards += 1;
          continue;
        }
        assertSecurityGeneration?.();
        const existsRemotely = await adapter.shardExists!(current.shardKey);
        assertSecurityGeneration?.();
        if (existsRemotely) {
          verifiedThisCycle.add(current.shardKey);
          reusedShards += 1;
          continue;
        }

        // Shard missing remotely (new edit, password rotation, restored from
        // local backup, or externally deleted) -- encrypt and upload before
        // publishing the manifest.
        const shardPayload: SyncPayload = {
          hosts: [],
          keys: [],
          identities: [],
          snippets: [],
          customGroups: [],
          portForwardingRules: [],
          knownHosts: [],
          aiSessions: [current.session],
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
        assertSecurityGeneration?.();
        await adapter.putShard!(current.shardKey, encryptedShard);
        assertSecurityGeneration?.();
        verifiedThisCycle.add(current.shardKey);
        uploadedShards += 1;
      }
    }),
  );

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
  assertSecurityGeneration?: () => void;
}): Promise<{
  payload: SyncPayload;
  downloadedShards: number;
  localCacheHits: number;
}> {
  const { adapter, payload, masterPassword, localSessions, assertSecurityGeneration } = params;
  const manifest = payload.aiSessionShards;
  if (!manifest || manifest.version !== 1 || !Array.isArray(manifest.entries)) {
    return { payload, downloadedShards: 0, localCacheHits: 0 };
  }

  assertSecurityGeneration?.();
  // Index local sessions by contentHash for zero-network reuse.
  const localByHash = new Map<string, AISession>();
  if (Array.isArray(localSessions) && localSessions.length > 0) {
    for (const session of localSessions) {
      assertSecurityGeneration?.();
      const { contentHash } = await computeSessionContentHash(session);
      localByHash.set(contentHash, session);
    }
  }

  let downloadedShards = 0;
  let localCacheHits = 0;
  const hydratedSessions: AISession[] = [];

  for (const entry of manifest.entries) {
    assertSecurityGeneration?.();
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

    const objectKey = entry.shardKey || entry.contentHash;
    assertSecurityGeneration?.();
    const shardFile = await adapter.getShard!(objectKey);
    assertSecurityGeneration?.();
    if (!shardFile) {
      throw new Error(
        `Missing remote AI session shard ${objectKey} for session ${entry.sessionId}`,
      );
    }

    const decrypted = await EncryptionService.decryptPayload(shardFile, masterPassword);
    assertSecurityGeneration?.();
    const session = decrypted.aiSessions?.[0];
    if (!session) {
      throw new Error(
        `Remote AI session shard ${objectKey} did not contain a session payload`,
      );
    }

    const { contentHash: actualHash } = await computeSessionContentHash(session);
    if (actualHash !== entry.contentHash) {
      throw new Error(
        `Remote AI session shard ${objectKey} failed integrity verification (got ${actualHash})`,
      );
    }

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
