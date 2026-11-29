export async function readLocalRdpClipboard(
  clipboard: Partial<Pick<Clipboard, 'read' | 'readText'>> | undefined,
): Promise<{ text: string; pngBytes: Uint8Array | null }> {
  let text = '';
  let pngBytes: Uint8Array | null = null;

  try {
    text = (await clipboard?.readText?.()) ?? '';
  } catch {
    // Image-only clipboards may not expose text.
  }

  try {
    const items = await clipboard?.read?.();
    for (const item of items ?? []) {
      if (item.types.includes('image/png')) {
        const blob = await item.getType('image/png');
        pngBytes = new Uint8Array(await blob.arrayBuffer());
        break;
      }
    }
  } catch {
    // Keep text sync working if image reads are unsupported or denied.
  }

  return { text, pngBytes };
}
