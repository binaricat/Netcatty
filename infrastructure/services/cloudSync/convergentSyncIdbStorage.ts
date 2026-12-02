/**
 * IndexedDB persistence for large encrypted convergent sync records
 * (replica state and per-provider baselines).
 *
 * Storing full convergent baselines in localStorage hits Chromium's per-origin
 * storage quota when payloads grow (e.g. multi-provider setups with synced AI
 * chat sessions). Offloading these encrypted records to IndexedDB avoids
 * localStorage quota exhaustion and lets us store raw encrypted Uint8Array
 * bytes without Base64 expansion.
 *
 * Layout:
 * - db `netcatty_convergent_sync`
 *   - object store `records` (keyPath `key`): `{ key, value, updatedAt }`
 */

export const CONVERGENT_SYNC_IDB_NAME = 'netcatty_convergent_sync';
export const CONVERGENT_SYNC_IDB_VERSION = 1;
export const CONVERGENT_SYNC_IDB_STORE = 'records';

export interface ConvergentSyncIdbRecord {
  key: string;
  value: Uint8Array | string;
  updatedAt: number;
}

export function isConvergentSyncIdbAvailable(): boolean {
  return typeof indexedDB !== 'undefined' && indexedDB !== null;
}

function requestToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB request failed'));
  });
}

function transactionDone(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = () => reject(transaction.error ?? new Error('IndexedDB transaction aborted'));
    transaction.onerror = () => reject(transaction.error ?? new Error('IndexedDB transaction failed'));
  });
}

let openPromise: Promise<IDBDatabase> | null = null;

function upgradeDatabase(db: IDBDatabase): void {
  if (!db.objectStoreNames.contains(CONVERGENT_SYNC_IDB_STORE)) {
    db.createObjectStore(CONVERGENT_SYNC_IDB_STORE, { keyPath: 'key' });
  }
}

export function openConvergentSyncIdb(): Promise<IDBDatabase> {
  if (!isConvergentSyncIdbAvailable()) {
    return Promise.reject(new Error('IndexedDB is not available'));
  }
  if (!openPromise) {
    openPromise = new Promise((resolve, reject) => {
      const request = indexedDB.open(CONVERGENT_SYNC_IDB_NAME, CONVERGENT_SYNC_IDB_VERSION);
      request.onupgradeneeded = () => upgradeDatabase(request.result);
      request.onsuccess = () => {
        const db = request.result;
        db.onclose = () => { openPromise = null; };
        db.onversionchange = () => {
          db.close();
          openPromise = null;
        };
        resolve(db);
      };
      request.onerror = () => {
        openPromise = null;
        reject(request.error ?? new Error('Failed to open convergent sync IndexedDB'));
      };
      request.onblocked = () => {
        openPromise = null;
      };
    });
  }
  return openPromise;
}

export function resetConvergentSyncIdbForTests(): void {
  openPromise = null;
}

export async function idbGetSyncRecord(
  key: string,
  db?: IDBDatabase,
): Promise<Uint8Array | string | null> {
  const database = db ?? await openConvergentSyncIdb();
  const transaction = database.transaction(CONVERGENT_SYNC_IDB_STORE, 'readonly');
  const record = await requestToPromise(
    transaction.objectStore(CONVERGENT_SYNC_IDB_STORE).get(key) as IDBRequest<ConvergentSyncIdbRecord | undefined>,
  );
  if (!record || record.value == null) return null;
  const val: unknown = record.value;
  if (val instanceof Uint8Array || typeof val === 'string') {
    return val;
  }
  if (val instanceof ArrayBuffer) {
    return new Uint8Array(val);
  }
  if (ArrayBuffer.isView(val)) {
    return new Uint8Array(val.buffer, val.byteOffset, val.byteLength);
  }
  return null;
}

export async function idbPutSyncRecord(
  key: string,
  value: Uint8Array | string,
  db?: IDBDatabase,
): Promise<void> {
  const database = db ?? await openConvergentSyncIdb();
  const transaction = database.transaction(CONVERGENT_SYNC_IDB_STORE, 'readwrite');
  const record: ConvergentSyncIdbRecord = {
    key,
    value,
    updatedAt: Date.now(),
  };
  transaction.objectStore(CONVERGENT_SYNC_IDB_STORE).put(record);
  await transactionDone(transaction);
}

/**
 * Atomically insert a record only when `key` is absent in IndexedDB.
 * Used by lazy localStorage->IndexedDB migration so an asynchronous read path
 * can never overwrite a newer record committed by a concurrent sync write.
 */
export async function idbPutSyncRecordIfAbsent(
  key: string,
  value: Uint8Array | string,
  db?: IDBDatabase,
): Promise<boolean> {
  const database = db ?? await openConvergentSyncIdb();
  const transaction = database.transaction(CONVERGENT_SYNC_IDB_STORE, 'readwrite');
  const done = transactionDone(transaction);
  const store = transaction.objectStore(CONVERGENT_SYNC_IDB_STORE);
  let inserted = false;
  await new Promise<void>((resolve, reject) => {
    const getReq = store.get(key) as IDBRequest<ConvergentSyncIdbRecord | undefined>;
    getReq.onsuccess = () => {
      const existing = getReq.result;
      if (existing && existing.value != null) {
        inserted = false;
        resolve();
        return;
      }
      inserted = true;
      const putReq = store.put({
        key,
        value,
        updatedAt: Date.now(),
      } satisfies ConvergentSyncIdbRecord);
      putReq.onsuccess = () => resolve();
      putReq.onerror = () => reject(putReq.error ?? new Error('IndexedDB put failed'));
    };
    getReq.onerror = () => reject(getReq.error ?? new Error('IndexedDB get failed'));
  });
  await done;
  return inserted;
}

export async function idbDeleteSyncRecords(
  keys: readonly string[],
  db?: IDBDatabase,
): Promise<void> {
  if (keys.length === 0) return;
  const database = db ?? await openConvergentSyncIdb();
  const transaction = database.transaction(CONVERGENT_SYNC_IDB_STORE, 'readwrite');
  const store = transaction.objectStore(CONVERGENT_SYNC_IDB_STORE);
  for (const key of keys) {
    store.delete(key);
  }
  await transactionDone(transaction);
}

export async function idbDeleteSyncRecord(key: string, db?: IDBDatabase): Promise<void> {
  await idbDeleteSyncRecords([key], db);
}
