export function getExportablePublicKey(publicKey?: string | null): string | null {
  if (typeof publicKey !== "string") return null;
  const trimmed = publicKey.trim();
  return trimmed.length > 0 ? trimmed : null;
}

export function hasExportablePublicKey(publicKey?: string | null): boolean {
  return getExportablePublicKey(publicKey) !== null;
}

export function isKeychainExportDisabled(params: {
  exportHost: unknown;
  exportLocation: string;
  exportFilename: string;
  publicKey?: string | null;
  isExporting: boolean;
}): boolean {
  return (
    !params.exportHost ||
    !params.exportLocation ||
    !params.exportFilename ||
    !hasExportablePublicKey(params.publicKey) ||
    params.isExporting
  );
}
