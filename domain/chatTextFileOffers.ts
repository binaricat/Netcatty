import { validateChatTextFile, type ChatTextFile } from './chatTextFile.shared.mjs';

const offerLabel = 'netcatty-file';
const maxOffers = 4;
// JSON-escaped text can take up to six characters per input byte.
const maxEncodedOffer = 6 * 256 * 1024 + 1024;
const fence = /^ {0,3}(`{3,}|~{3,})([^\r\n]*)\r?\n?$/;

export function splitChatTextFileOffers(
  source: string,
  options?: { omitFileBlocks?: boolean; preserveOffsets?: boolean },
): { markdown: string; files: ChatTextFile[] } {
  if (!source.includes(offerLabel)) return { markdown: source, files: [] };
  const lines = source.split(/(?<=\n)/);
  const files: ChatTextFile[] = [];
  const output: string[] = [];
  let open: { start: number; marker: string; offer: boolean } | undefined;
  // Plain-text DOM highlights must use offsets in the original text node.
  const omit = (start: number, end: number) => {
    if (options?.preserveOffsets) {
      for (let i = start; i < end; i++) output.push('\0'.repeat(lines[i].length));
    } else output.push('\n');
  };

  for (let index = 0; index < lines.length; index++) {
    const line = lines[index];
    const match = fence.exec(line);
    if (!open) {
      if (!match || (match[1][0] === '`' && match[2].includes('`'))) {
        output.push(line);
        continue;
      }
      open = { start: index, marker: match[1], offer: match[2].trim() === offerLabel };
    } else if (match && match[1][0] === open.marker[0] && match[1].length >= open.marker.length && !match[2].trim()) {
      if (open.offer && options?.omitFileBlocks) {
        omit(open.start, index + 1);
        open = undefined;
        continue;
      }
      const block = lines.slice(open.start + 1, index);
      // A JSON object is the single wire shape. Reject incomplete or malformed
      // offers by leaving the original Markdown visible instead of hiding it.
      let file: ChatTextFile | null = null;
      if (open.offer && files.length < maxOffers && block.length === 1 && block[0].length <= maxEncodedOffer) {
        try { file = validateChatTextFile(JSON.parse(block[0])); } catch { /* Keep literal Markdown. */ }
      }
      if (file) { files.push(file); output.push('\n'); }
      else output.push(lines.slice(open.start, index + 1).join(''));
      open = undefined;
    }
  }
  if (open?.offer && options?.omitFileBlocks) omit(open.start, lines.length);
  else if (open) output.push(lines.slice(open.start).join(''));
  return { markdown: output.join(''), files };
}
