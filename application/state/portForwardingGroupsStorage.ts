import { useMemo, useSyncExternalStore } from "react";
import type { PortForwardingGroup as Group } from "../../domain/models";
import { normalizeForwardGroups } from "../../domain/portForwardingLibrary";
import { mergeSyncPayloads } from "../../domain/syncMerge";
import { STORAGE_KEY_PF_GROUPS } from "../../infrastructure/config/storageKeys";
import {
  localStorageAdapter,
  LOCAL_STORAGE_ADAPTER_CHANGED_EVENT,
} from "../../infrastructure/persistence/localStorageAdapter";
import { withVaultImportLock } from "./vaultManagedImportLock";

export const readForwardGroups = () =>
  normalizeForwardGroups(localStorageAdapter.read(STORAGE_KEY_PF_GROUPS));

export function writeForwardGroups(groups: Group[]) {
  if (!localStorageAdapter.write(STORAGE_KEY_PF_GROUPS, normalizeForwardGroups(groups))) {
    throw new Error("pf.manage.saveFailed");
  }
}

// Read inside the same cross-window lock used by imports. A null result
// rejects a mutation (for example, a duplicate name) without writing.
export function mutateForwardGroups(update: (current: Group[]) => Group[] | null) {
  return withVaultImportLock("vault", async () => {
    const next = update(readForwardGroups());
    if (!next) return false;
    writeForwardGroups(next);
    return true;
  });
}

export function applyForwardGroups(groups: Group[], base: Group[], replace = false) {
  return mutateForwardGroups((local) => {
    const remote = normalizeForwardGroups(groups);
    if (replace || JSON.stringify(local) === JSON.stringify(base)) return remote;
    // Preserve changes made while preparing the incoming sync snapshot.
    const payload = (portForwardingGroups: Group[]) => ({
      hosts: [],
      keys: [],
      snippets: [],
      customGroups: [],
      syncedAt: 0,
      portForwardingGroups,
    });
    return mergeSyncPayloads(payload(base), payload(local), payload(remote)).payload.portForwardingGroups ?? [];
  });
}

const snapshot = () => localStorageAdapter.readString(STORAGE_KEY_PF_GROUPS);
function subscribe(listener: () => void) {
  const change = (e: Event) => {
    const key =
      e.type === "storage" ? (e as StorageEvent).key : (e as CustomEvent<{ key: string }>).detail?.key;
    if (!key || key === STORAGE_KEY_PF_GROUPS) listener();
  };
  window.addEventListener("storage", change);
  window.addEventListener(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, change);
  return () => {
    window.removeEventListener("storage", change);
    window.removeEventListener(LOCAL_STORAGE_ADAPTER_CHANGED_EVENT, change);
  };
}
export function useForwardGroups() {
  const raw = useSyncExternalStore(subscribe, snapshot, snapshot);
  return useMemo(() => {
    try {
      return normalizeForwardGroups(JSON.parse(raw ?? "[]"));
    } catch {
      return [];
    }
  }, [raw]);
}
