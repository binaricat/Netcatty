export function fingerprintRdpClipboardPng(bytes: Uint8Array): string {
  // FNV-1a plus the byte length is sufficient for clipboard echo detection.
  let hash = 0x811c9dc5;
  for (const byte of bytes) {
    hash = Math.imul(hash ^ byte, 0x01000193);
  }
  return `${bytes.length}:${(hash >>> 0).toString(16)}`;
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
  const pngFingerprint = pngBytes?.length ? fingerprintRdpClipboardPng(pngBytes) : null;
  const sendPng = pngFingerprint !== null && (force || pngFingerprint !== lastPngFingerprint);
  return {
    text: text && (force || text !== lastText) ? text : null,
    pngBytes: sendPng ? pngBytes : null,
    pngFingerprint: sendPng ? pngFingerprint : null,
  };
}
