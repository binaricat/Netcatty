import { normalizeTitleNamingPreference } from '../../domain/aiSessionTitle';
import { STORAGE_KEY_AI_TITLE_NAMING_PREFERENCE } from '../../infrastructure/config/storageKeys';
import { localStorageAdapter } from '../../infrastructure/persistence/localStorageAdapter';

// Intentionally local; this key is not part of the sync/settings payload.
export function readTitleNamingPreference(): string {
  return normalizeTitleNamingPreference(localStorageAdapter.readString(STORAGE_KEY_AI_TITLE_NAMING_PREFERENCE));
}

export function saveTitleNamingPreference(value: string): boolean {
  return localStorageAdapter.writeString(
    STORAGE_KEY_AI_TITLE_NAMING_PREFERENCE,
    normalizeTitleNamingPreference(value),
  );
}
