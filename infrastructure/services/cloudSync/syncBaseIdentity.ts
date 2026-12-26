const originalTags = new WeakMap<object, string>();

export function syncBaseWriteTag(encoded: string | null | undefined): string | undefined {
  if (typeof encoded !== 'string' || encoded.length === 0) return undefined;
  if (encoded.length <= 64) return `${encoded.length}:${encoded}`;
  return `${encoded.length}:${encoded.slice(0, 32)}:${encoded.slice(-32)}`;
}

// Local encrypted metadata only. A rotation is not a fresh acceptance of
// the payload. Preserve the initial write's identity even over many rotations.

export function withBaseIdentity(value: unknown, tag?: string): unknown {
  if (!tag || !value || typeof value !== 'object' || Array.isArray(value)) return value;
  return { ...value, __netcattyBaseWriteTag: originalTags.get(value) ?? tag };
}

// Never expose storage-only metadata in a sync payload or cloud upload.
export function unpackLocalIdentity<T>(value: T): T {
  if (value && typeof value === 'object' && '__netcattyBaseWriteTag' in value) {
    const tag = value.__netcattyBaseWriteTag;
    if (typeof tag === 'string' && tag) {
      originalTags.set(value, tag);
      Reflect.deleteProperty(value, '__netcattyBaseWriteTag');
    }
  }
  return value;
}

export function originalBaseTag(value: object, encoded: string): string | undefined {
  return originalTags.get(value) ?? syncBaseWriteTag(encoded);
}
