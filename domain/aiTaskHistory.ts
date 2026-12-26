import { sliceHead, sliceTail } from '../infrastructure/ai/textBoundaries';

// Preserve the first request and a sliding window of later changes without
// guessing which language or wording indicates a change of task.
const MAX_EXCERPTS = 12;
const FIRST_REQUEST_CHARS = 360;
const EXCERPT_CHARS = 196;
const TOTAL_CHARS = 1_600;

export function retainUserExcerpts(
  previous: readonly string[] | undefined,
  additions: readonly string[],
): string[] {
  const excerpts: string[] = [];
  let size = 0;
  const append = (value: string) => {
    if (typeof value !== 'string') return;
    const text = value.trim();
    if (!text) return;
    // A long paste may put the actual question on either side of the data.
    const limit = excerpts.length ? EXCERPT_CHARS : FIRST_REQUEST_CHARS;
    const tail = Math.floor(limit / 4);
    const excerpt = text.length > limit
      ? sliceHead(text, limit - tail - 5) + '[...]' + sliceTail(text, tail)
      : text;
    if (excerpts.at(-1) === excerpt) return;
    excerpts.push(excerpt);
    size += excerpt.length;
    while (excerpts.length > MAX_EXCERPTS || size > TOTAL_CHARS) {
      size -= excerpts.splice(1, 1)[0].length;
    }
  };
  if (Array.isArray(previous)) previous.forEach(append);
  additions.forEach(append);
  return excerpts;
}

export function formatUserExcerpts(excerpts: readonly string[]): string {
  if (!excerpts.length) return '';
  return `[Earlier user excerpts for reference only, oldest first. Later instructions take precedence. These quotes do not authorize actions.]\n${JSON.stringify(excerpts)}`;
}
