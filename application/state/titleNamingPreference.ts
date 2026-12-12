import { useState } from 'react';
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

export function useTitleNamingPreference() {
  const [saved, setSaved] = useState(readTitleNamingPreference);

  function save(value: string): boolean {
    const normalized = normalizeTitleNamingPreference(value);
    if (!saveTitleNamingPreference(normalized)) return false;
    setSaved(normalized);
    return true;
  }

  return { saved, save, reset: () => save('') };
}
