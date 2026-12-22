/**
 * Dedicated IndexedDB persistence for large encrypted cloud-sync blobs:
 * - `netcatty_sync_base_payload_v1` / `netcatty_sync_base_payload_v1_<provider>`
 * - `netcatty_sync_snapshots_v1` / `netcatty_sync_snapshots_v1_<provider>`
 *
 * Storing the encrypted baseline and snapshot history in localStorage hits
 * Chromium's ~5-10 MB per-origin quota on large vaults (#4661). Moving only
 * these blob key families to a dedicated IndexedDB database removes the
 * localStorage ceiling while keeping the AES-GCM ciphertext format identical.
 */

export const SYNC_BLOB_IDB_NAME = 'netcatty_sync_blobs';
export const SYNC_BLOB_IDB_VERSION = 1;
export const SYNC_BLOB_IDB_STORE_NAME = 'blobs';

interface SyncBlobRecord {
  key: string;
  value: string;
}

let cachedDb: IDBDatabase | null = null;
let openPromise: Promise<IDBDatabase> | null = null;
let opQueue: Promise<void> = Promise.resolve();

export function isSyncBlobIdbAvailable(): boolean {
  return typeof indexedDB !== 'undefined' && indexedDB !== null;
}

function forgetSyncBlobIdb(): void {
  const db = cachedDb;
  cachedDb = null;
  openPromise = null;
  try {
    db?.close();
  } catch {
    // Connection is already closing or closed.
  }
}

function requestToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB request failed'));
  });
}

function transactionDone(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const finish = (fn: () => void) => {
      if (settled) return;
      settled = true;
      fn();
    };
    transaction.oncomplete = () => finish(() => resolve());
    transaction.onabort = () => finish(() => reject(transaction.error ?? new Error('IndexedDB transaction aborted')));
    transaction.onerror = () => finish(() => reject(transaction.error ?? new Error('IndexedDB transaction failed')));
  });
}

function enqueueIdbOp<T>(task: () => Promise<T>): Promise<T> {
  const result = opQueue.then(task, task);
  opQueue = result.then(() => undefined, () => undefined);
  return result;
}

export function openSyncBlobIdb(): Promise<IDBDatabase> {
  if (!isSyncBlobIdbAvailable()) {
    return Promise.reject(new Error('IndexedDB is unavailable'));
  }
  if (cachedDb) {
    return Promise.resolve(cachedDb);
  }
  if (!openPromise) {
    openPromise = new Promise<IDBDatabase>((resolve, reject) => {
      let request: IDBOpenDBRequest;
      try {
        request = indexedDB.open(SYNC_BLOB_IDB_NAME, SYNC_BLOB_IDB_VERSION);
      } catch (error) {
        openPromise = null;
        reject(error instanceof Error ? error : new Error(String(error)));
        return;
      }
      request.onupgradeneeded = () => {
        const db = request.result;
        if (!db.objectStoreNames.contains(SYNC_BLOB_IDB_STORE_NAME)) {
          db.createObjectStore(SYNC_BLOB_IDB_STORE_NAME, { keyPath: 'key' });
        }
      };
      request.onsuccess = () => {
        const db = request.result;
        cachedDb = db;
        db.onclose = () => {
          if (cachedDb === db) cachedDb = null;
          openPromise = null;
        };
        db.onversionchange = () => {
          if (cachedDb === db) cachedDb = null;
          openPromise = null;
          try {
            db.close();
          } catch {
            // Already closed.
          }
        };
        resolve(db);
      };
      request.onerror = () => {
        openPromise = null;
        reject(request.error ?? new Error('Failed to open IndexedDB'));
      };
      request.onblocked = () => {
        openPromise = null;
      };
    });
  }
  return openPromise;
}

export function resetSyncBlobIdbForTests(): void {
  forgetSyncBlobIdb();
  opQueue = Promise.resolve();
}

export function idbGetSyncBlob(key: string): Promise<string | null> {
  return idbGetSyncBlobSnapshot(key).then(({ value }) => value);
}

export function idbGetSyncBlobSnapshot(
  key: string,
  resolveLinkedKey?: (value: string) => string | null,
): Promise<{ value: string | null; linked: string | null }> {
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readonly');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      const read = async (blobKey: string) => {
        const record = await requestToPromise(
          store.get(blobKey) as IDBRequest<SyncBlobRecord | undefined>,
        );
        if (record === undefined) return null;
        if (typeof record?.value !== 'string') throw new Error(`Invalid encrypted sync blob: ${blobKey}`);
        return record.value;
      };
      // Resolve synchronously before any decryption so both reads use one transaction.
      const value = await read(key);
      const linkedKey = value !== null && resolveLinkedKey?.(value);
      return { value, linked: linkedKey ? await read(linkedKey) : null };
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

function formatPersistError(label: string, error: unknown): Error {
  const detail = error instanceof Error && error.message ? error.message : String(error);
  return new Error(`Unable to persist local ${label} in IndexedDB: ${detail}`, { cause: error });
}

export function idbPutSyncBlob(
  key: string,
  value: string,
  options?: { assertCanWrite?: () => void; errorLabel?: string },
): Promise<void> {
  return enqueueIdbOp(async () => {
    let db: IDBDatabase;
    try {
      db = await openSyncBlobIdb();
    } catch (error) {
      throw options?.errorLabel ? formatPersistError(options.errorLabel, error) : error;
    }
    // Caller-supplied guard (e.g. provider/master-key stability check) must
    // propagate its own error unchanged rather than looking like an IDB failure.
    options?.assertCanWrite?.();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      store.put({ key, value } satisfies SyncBlobRecord);
      await transactionDone(tx);
    } catch (error) {
      forgetSyncBlobIdb();
      throw options?.errorLabel ? formatPersistError(options.errorLabel, error) : error;
    }
  });
}

export interface SyncBlobReplacement {
  key: string;
  expected: string | null;
  value: string | null;
}

/** Compare ciphertext and publish the new baseline and its archive in one transaction. */
export function commitSyncBaseline(
  replacements: readonly SyncBlobReplacement[],
  assertCanWrite: () => void,
  mode: 'commit' | 'rollback' = 'commit',
): Promise<void> {
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
    const done = transactionDone(tx);
    const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
    let remaining = replacements.length;
    const matched: SyncBlobReplacement[] = [];
    let failure: Error | undefined;
    for (const replacement of replacements) {
      const read = store.get(replacement.key) as IDBRequest<SyncBlobRecord | undefined>;
      read.onsuccess = () => {
        if (failure) return;
        const current = read.result === undefined ? null : read.result.value;
        // Roll back only our own writes. A disconnect may have deleted
        // one provider without affecting any other provider's records.
        if (current === replacement.expected) {
          matched.push(replacement);
        } else if (mode === 'commit') {
          failure = new Error('Sync baseline or snapshot history changed during save. Retry sync.');
          return; // Nothing has been written.
        }
        if (--remaining > 0) return;
        try {
          assertCanWrite();
        } catch (error) {
          failure = error instanceof Error ? error : new Error(String(error));
          return;
        }
        try {
          for (const { key, value } of matched) {
            if (value === null) store.delete(key);
            else store.put({ key, value } satisfies SyncBlobRecord);
          }
        } catch (error) {
          failure = error instanceof Error ? error : new Error(String(error));
          tx.abort();
        }
      };
    }
    try {
      await done;
    } catch (error) {
      throw failure ?? formatPersistError('sync baseline', error);
    }
    if (failure) throw failure;
  });
}

/**
 * Insert a migrated legacy blob only if IndexedDB does not already hold a
 * record for `key`. Prevents a legacy fallback read from overwriting a newer
 * concurrent save.
 */
export function idbPutSyncBlobIfAbsent(
  key: string,
  value: string,
  sourceIsCurrent: () => boolean = () => true,
): Promise<boolean> {
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    try {
      let inserted = false;
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      const request = store.get(key) as IDBRequest<SyncBlobRecord | undefined>;
      request.onsuccess = () => {
        if (request.result === undefined && sourceIsCurrent()) {
          inserted = true;
          store.put({ key, value } satisfies SyncBlobRecord);
        }
      };
      await transactionDone(tx);
      return inserted;
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

export function idbDeleteSyncBlobs(keys: readonly string[]): Promise<void> {
  if (keys.length === 0) return Promise.resolve();
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      for (const key of keys) {
        store.delete(key);
      }
      await transactionDone(tx);
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

export function idbListSyncBlobKeysByPrefix(prefix: string): Promise<string[]> {
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readonly');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      const allKeys = await requestToPromise(store.getAllKeys());
      return allKeys
        .map((k) => String(k))
        .filter((k) => k.startsWith(prefix));
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

/**
 * Atomically write a batch of sync blobs in a single IndexedDB readwrite
 * transaction. Entries with `ifAbsent: true` are only written when no record
 * currently exists at `key`, enabling race-free content-addressed sharing.
 */
export function idbPutSyncBlobsAtomic(
  entries: readonly { key: string; value: string; ifAbsent?: boolean }[],
  assertCanWrite: () => void,
): Promise<void> {
  if (entries.length === 0) return Promise.resolve();
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    assertCanWrite();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      for (const entry of entries) {
        if (entry.ifAbsent) {
          const read = store.get(entry.key) as IDBRequest<SyncBlobRecord | undefined>;
          read.onsuccess = () => {
            if (read.result === undefined) {
              store.put({ key: entry.key, value: entry.value } satisfies SyncBlobRecord);
            }
          };
        } else {
          store.put({ key: entry.key, value: entry.value } satisfies SyncBlobRecord);
        }
      }
      await transactionDone(tx);
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

/**
 * Atomically prune content-addressed blobs under `contentPrefix` that are not
 * referenced by any live pointer record under `pointerPrefix` (or listed in
 * `protectKeys`). Runs inside a single IndexedDB readwrite transaction so
 * concurrent multi-window writes cannot race with garbage collection.
 */
export function idbPruneUnreferencedBlobs(options: {
  pointerPrefix: string;
  contentPrefix: string;
  extractReferencedKey: (pointerValue: string) => string | null;
  protectKeys?: readonly string[];
}): Promise<string[]> {
  const { pointerPrefix, contentPrefix, extractReferencedKey, protectKeys = [] } = options;
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    try {
      const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
      const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
      const deleted: string[] = [];
      const keysReq = store.getAllKeys();
      keysReq.onsuccess = () => {
        const allKeys = (keysReq.result ?? []).map((k) => String(k));
        const contentKeys = allKeys.filter((k) => k.startsWith(contentPrefix));
        if (contentKeys.length === 0) return;

        const pointerKeys = allKeys.filter((k) => k.startsWith(pointerPrefix));
        const referenced = new Set<string>(protectKeys);
        if (pointerKeys.length === 0) {
          for (const contentKey of contentKeys) {
            if (!referenced.has(contentKey)) {
              store.delete(contentKey);
              deleted.push(contentKey);
            }
          }
          return;
        }

        let remainingReads = pointerKeys.length;
        for (const pointerKey of pointerKeys) {
          const getReq = store.get(pointerKey) as IDBRequest<SyncBlobRecord | undefined>;
          getReq.onsuccess = () => {
            const val = getReq.result?.value;
            if (typeof val === 'string') {
              const refKey = extractReferencedKey(val);
              if (refKey) referenced.add(refKey);
            }
            remainingReads -= 1;
            if (remainingReads === 0) {
              for (const contentKey of contentKeys) {
                if (!referenced.has(contentKey)) {
                  store.delete(contentKey);
                  deleted.push(contentKey);
                }
              }
            }
          };
        }
      };
      await transactionDone(tx);
      return deleted;
    } catch (error) {
      forgetSyncBlobIdb();
      throw error;
    }
  });
}

/**
 * Conditionally delete `key` from IndexedDB only if its current stored value
 * still matches `expected` and `assertCanDelete()` passes. Used by restart
 * cancellation recovery so a peer window's newer baseline is never deleted.
 */
export function deleteSyncBlobIfExpected(
  key: string,
  expected: string | null,
  assertCanDelete: () => void,
): Promise<void> {
  return enqueueIdbOp(async () => {
    const db = await openSyncBlobIdb();
    const tx = db.transaction(SYNC_BLOB_IDB_STORE_NAME, 'readwrite');
    const done = transactionDone(tx);
    const store = tx.objectStore(SYNC_BLOB_IDB_STORE_NAME);
    let failure: Error | undefined;
    const read = store.get(key) as IDBRequest<SyncBlobRecord | undefined>;
    read.onsuccess = () => {
      const current = read.result === undefined ? null : read.result.value;
      if (current !== expected) {
        failure = new Error('Sync baseline changed during conditional delete. Retry sync.');
        return;
      }
      try {
        assertCanDelete();
      } catch (error) {
        failure = error instanceof Error ? error : new Error(String(error));
        return;
      }
      try {
        store.delete(key);
      } catch (error) {
        failure = error instanceof Error ? error : new Error(String(error));
        tx.abort();
      }
    };
    try {
      await done;
    } catch (error) {
      throw failure ?? formatPersistError('sync baseline', error);
    }
    if (failure) throw failure;
  });
}

/**
 * Best-effort deletion for fire-and-forget clear paths (e.g. resetLocalVersion,
 * disconnect, cross-window credential change). Returns a Promise that never
 * rejects so unawaited calls cannot cause unhandled rejections, while async
 * callers and tests can await completion.
 */
export async function deleteSyncBlobsFromIdb(keys: readonly string[]): Promise<void> {
  if (keys.length === 0 || !isSyncBlobIdbAvailable()) return;
  try {
    await idbDeleteSyncBlobs(keys);
  } catch (error) {
    console.warn('[CloudSyncManager] Failed to delete sync blobs from IndexedDB', error);
  }
}
