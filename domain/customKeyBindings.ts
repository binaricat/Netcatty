import { CustomKeyBindings, KeyBinding, KeyBindingExtra } from './models';

/**
 * Expand user-added secondary chords into real bindings so the dispatcher can
 * match them like any default shortcut. `extraOf` keeps them out of the
 * one-row-per-action settings list.
 */
const expandExtraKeyBindings = (
  bindings: readonly KeyBinding[],
  customKeyBindings: CustomKeyBindings,
): KeyBinding[] => {
  const expanded: KeyBinding[] = [];
  for (const binding of bindings) {
    expanded.push(binding);
    (customKeyBindings[binding.id]?.extra ?? []).forEach((extra, index) => {
      const mac = extra.mac ?? 'Disabled';
      const pc = extra.pc ?? 'Disabled';
      if (mac === 'Disabled' && pc === 'Disabled') return;
      expanded.push({
        ...binding,
        id: `${binding.id}::extra-${index}`,
        mac,
        pc,
        extraOf: binding.id,
      });
    });
  }
  return expanded;
};

export const resolveKeyBindings = (
  defaults: readonly KeyBinding[],
  customKeyBindings: CustomKeyBindings,
): KeyBinding[] => {
  let merged = defaults.map(binding => {
    const custom = customKeyBindings[binding.id];
    if (!custom) return binding;
    return {
      ...binding,
      mac: custom.mac ?? binding.mac,
      pc: custom.pc ?? binding.pc,
    };
  });

  for (const scheme of ['mac', 'pc'] as const) {
    const customChords = { sftp: new Set<string>(), app: new Set<string>() };
    for (const binding of merged) {
      if (customKeyBindings[binding.id]?.[scheme] != null && binding[scheme] !== 'Disabled') {
        customChords[binding.category === 'sftp' ? 'sftp' : 'app'].add(binding[scheme]);
      }
      for (const extra of customKeyBindings[binding.id]?.extra ?? []) {
        const chord = extra[scheme];
        if (chord && chord !== 'Disabled') {
          customChords[binding.category === 'sftp' ? 'sftp' : 'app'].add(chord);
        }
      }
    }

    // SFTP has its own input context; all other categories share the app-level handler.
    // Custom shortcuts win over defaults in that context; custom conflicts remain unchanged.
    merged = merged.map(binding => (
      customKeyBindings[binding.id]?.[scheme] == null &&
      customChords[binding.category === 'sftp' ? 'sftp' : 'app'].has(binding[scheme])
        ? { ...binding, [scheme]: 'Disabled' }
        : binding
    ));
  }

  return expandExtraKeyBindings(merged, customKeyBindings);
};

const SYNC_VERSION_FIELD = '__netcattySyncVersion';
const SYNC_ORIGIN_FIELD = '__netcattySyncOrigin';

export interface CustomKeyBindingsStorageRecord {
  bindings: CustomKeyBindings;
  version: number;
  origin: string;
}

export const serializeCustomKeyBindings = (bindings: CustomKeyBindings): string =>
  JSON.stringify(bindings);

export const areCustomKeyBindingsEqual = (a: CustomKeyBindings, b: CustomKeyBindings): boolean =>
  serializeCustomKeyBindings(a) === serializeCustomKeyBindings(b);

export const parseCustomKeyBindingsStorageRecord = (
  value: unknown,
): CustomKeyBindingsStorageRecord | null => {
  let candidate = value;
  if (typeof candidate === 'string') {
    try {
      candidate = JSON.parse(candidate);
    } catch {
      return null;
    }
  }

  if (!candidate || typeof candidate !== 'object') {
    return null;
  }

  const record = candidate as Record<string, unknown>;
  if (
    typeof record.version === 'number' &&
    typeof record.origin === 'string' &&
    record.bindings &&
    typeof record.bindings === 'object'
  ) {
    return {
      version: record.version,
      origin: record.origin,
      bindings: record.bindings as CustomKeyBindings,
    };
  }

  if (
    typeof record[SYNC_VERSION_FIELD] === 'number' &&
    typeof record[SYNC_ORIGIN_FIELD] === 'string' &&
    record.bindings &&
    typeof record.bindings === 'object'
  ) {
    return {
      version: record[SYNC_VERSION_FIELD] as number,
      origin: record[SYNC_ORIGIN_FIELD] as string,
      bindings: record.bindings as CustomKeyBindings,
    };
  }

  return {
    version: 0,
    origin: 'legacy',
    bindings: candidate as CustomKeyBindings,
  };
};

export const serializeCustomKeyBindingsStorageRecord = (
  record: CustomKeyBindingsStorageRecord,
): string =>
  JSON.stringify({
    [SYNC_VERSION_FIELD]: record.version,
    [SYNC_ORIGIN_FIELD]: record.origin,
    bindings: record.bindings,
  });

export const nextCustomKeyBindingsSyncVersion = (
  currentVersion: number,
  now: number = Date.now(),
): number => Math.max(now, currentVersion + 1);

export const shouldApplyIncomingCustomKeyBindingsRecord = (
  current: Pick<CustomKeyBindingsStorageRecord, 'version' | 'origin'>,
  incoming: Pick<CustomKeyBindingsStorageRecord, 'version' | 'origin'>,
): boolean => {
  if (incoming.version !== current.version) {
    return incoming.version > current.version;
  }

  return incoming.origin > current.origin;
};

export const updateCustomKeyBinding = (
  bindings: CustomKeyBindings,
  bindingId: string,
  scheme: 'mac' | 'pc',
  newKey: string,
): CustomKeyBindings => ({
  ...bindings,
  [bindingId]: {
    ...bindings[bindingId],
    [scheme]: newKey,
  },
});

export const resetCustomKeyBinding = (
  bindings: CustomKeyBindings,
  bindingId: string,
  scheme?: 'mac' | 'pc',
): CustomKeyBindings => {
  if (!scheme) {
    const { [bindingId]: _removed, ...rest } = bindings;
    return rest;
  }

  const existing = bindings[bindingId];
  if (!existing) {
    return bindings;
  }

  const nextBinding = { ...existing };
  delete nextBinding[scheme];

  if (Object.keys(nextBinding).length === 0) {
    const { [bindingId]: _removed, ...rest } = bindings;
    return rest;
  }

  return {
    ...bindings,
    [bindingId]: nextBinding,
  };
};

const writeExtras = (
  bindings: CustomKeyBindings,
  bindingId: string,
  extra: KeyBindingExtra[],
): CustomKeyBindings => {
  const existing = bindings[bindingId] ?? {};
  const next = { ...existing, extra: extra.length > 0 ? extra : undefined };
  if (next.mac == null && next.pc == null && !next.extra) {
    const { [bindingId]: _removed, ...rest } = bindings;
    return rest;
  }
  return {
    ...bindings,
    [bindingId]: next,
  };
};

/** Append a secondary chord to a binding without touching its primary chord. */
export const addCustomKeyBindingExtra = (
  bindings: CustomKeyBindings,
  bindingId: string,
  scheme: 'mac' | 'pc',
  newKey: string,
): CustomKeyBindings => {
  const extra = [...(bindings[bindingId]?.extra ?? [])];
  extra.push({ [scheme]: newKey } as KeyBindingExtra);
  return writeExtras(bindings, bindingId, extra);
};

export const updateCustomKeyBindingExtra = (
  bindings: CustomKeyBindings,
  bindingId: string,
  index: number,
  scheme: 'mac' | 'pc',
  newKey: string,
): CustomKeyBindings => {
  const extra = [...(bindings[bindingId]?.extra ?? [])];
  if (index < 0 || index >= extra.length) return bindings;
  extra[index] = { ...extra[index], [scheme]: newKey };
  return writeExtras(bindings, bindingId, extra);
};

export const removeCustomKeyBindingExtra = (
  bindings: CustomKeyBindings,
  bindingId: string,
  index: number,
): CustomKeyBindings => {
  const extra = [...(bindings[bindingId]?.extra ?? [])];
  if (index < 0 || index >= extra.length) return bindings;
  extra.splice(index, 1);
  return writeExtras(bindings, bindingId, extra);
};
