export function buildRdpClipboardItemData({ text, pngBytes }: {
  text: string | null;
  pngBytes: Uint8Array | null;
}): Record<string, Blob> {
  const data: Record<string, Blob> = {};
  if (pngBytes) {
    const pngCopy = new Uint8Array(pngBytes.byteLength);
    pngCopy.set(pngBytes);
    data['image/png'] = new Blob([pngCopy], { type: 'image/png' });
  }
  if (text !== null) {
    data['text/plain'] = new Blob([text], { type: 'text/plain' });
  }
  return data;
}

export function fingerprintRdpClipboardPng(bytes: Uint8Array): string {
  // FNV-1a plus the byte length is sufficient for clipboard echo detection.
  let hash = 0x811c9dc5;
  for (const byte of bytes) {
    hash = Math.imul(hash ^ byte, 0x01000193);
  }
  return `${bytes.length}:${(hash >>> 0).toString(16)}`;
}

export function nextRdpClipboardGuardState({ text, pngBytes }: {
  text: string | null | undefined;
  pngBytes: Uint8Array | null;
}) {
  return {
    lastText: text || '',
    lastPngFingerprint: pngBytes?.length ? fingerprintRdpClipboardPng(pngBytes) : null,
  };
}

export function shouldPushLocalClipboardToRdp({
  clipboardSyncEnabled,
  viewOnly,
  force = false,
  stagedLocalFileCount,
}: {
  clipboardSyncEnabled: boolean;
  viewOnly: boolean;
  force?: boolean;
  stagedLocalFileCount: number;
}): boolean {
  if (viewOnly) return false;
  if (!force && (!clipboardSyncEnabled || stagedLocalFileCount > 0)) return false;
  return true;
}

export function selectRdpClipboardData({
  text,
  pngBytes,
  lastText,
  lastPngFingerprint,
  force = false,
}: {
  text: string | null | undefined;
  pngBytes: Uint8Array | null;
  lastText: string;
  lastPngFingerprint: string | null;
  force?: boolean;
}) {
  const current = nextRdpClipboardGuardState({ text, pngBytes });
  if (!force && current.lastText === lastText && current.lastPngFingerprint === lastPngFingerprint) {
    return { text: null, pngBytes: null, pngFingerprint: null };
  }
  return {
    text: current.lastText || null,
    pngBytes: current.lastPngFingerprint !== null ? pngBytes : null,
    pngFingerprint: current.lastPngFingerprint,
  };
}
