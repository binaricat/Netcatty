import { SYNC_STORAGE_KEYS, type MasterKeyConfig } from '../../../domain/sync';

const LOCK_NAME = 'netcatty-cloud-sync-storage-commit';
let localTail: Promise<unknown> = Promise.resolve();

/** Only hold this lock around local persistence, never provider network I/O. */
export function withSyncStorageCommitLock<T>(task: () => Promise<T>): Promise<T> {
  const locks = typeof navigator === 'undefined' ? undefined : navigator.locks;
  if (locks) return locks.request(LOCK_NAME, { mode: 'exclusive' }, task);
  const result = localTail.then(task);
  localTail = result.catch(() => {});
  return result;
}

type SyncStorageKeySource = {
  state: { masterKeyConfig?: MasterKeyConfig | null; unlockedKey?: { derivedKey: CryptoKey } | null };
  loadFromStorage?: (key: string) => unknown;
  getSyncSecurityGeneration?: () => number;
};

function fingerprint(config: MasterKeyConfig | null | undefined): string | undefined {
  if (!config) return undefined;
  return JSON.stringify([config.verificationHash, config.salt, config.kdf, config.kdfIterations]);
}

/** Recheck under the commit lock, including another window's persisted key. */
export function syncStorageKeyIsCurrent(source: SyncStorageKeySource, key?: CryptoKey): () => boolean {
  const config = fingerprint(source.state.masterKeyConfig);
  const generation = source.getSyncSecurityGeneration?.();
  const readPersisted = () => fingerprint(source.loadFromStorage?.(SYNC_STORAGE_KEYS.MASTER_KEY_CONFIG) as MasterKeyConfig | null);
  const persisted = readPersisted();
  return () => (key === undefined || key === source.state.unlockedKey?.derivedKey)
    && source.getSyncSecurityGeneration?.() === generation
    && fingerprint(source.state.masterKeyConfig) === config
    && readPersisted() === persisted
    && (config === undefined || persisted === undefined || config === persisted);
}

export function assertSyncStorageKeyCurrent(isCurrent: () => boolean): void {
  if (!isCurrent()) throw new Error('Master key changed before writing a sync record; retry sync');
}
