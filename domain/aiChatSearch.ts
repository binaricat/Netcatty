import { splitChatTextFileOffers } from './chatTextFileOffers';
import type { ChatMessage } from '../infrastructure/ai/types';

export const MAX_CHAT_SEARCH_MATCHES = 2_000;

export interface ChatSearchMatch {
  messageId: string;
  role: 'user' | 'assistant';
  /** 0-based occurrence index within this message's visible dialogue body. */
  occurrenceInMessage: number;
  start: number;
  end: number;
}

export interface ChatSearchResult {
  matches: ChatSearchMatch[];
  truncated: boolean;
  matchCountByMessageId: ReadonlyMap<string, number>;
}

export interface FindChatDialogueMatchesOptions {
  caseSensitive?: boolean;
  maxMatches?: number;
}

const EMPTY_RESULT: ChatSearchResult = {
  matches: [],
  truncated: false,
  matchCountByMessageId: new Map(),
};

/**
 * Linear-time Markdown link/image label extractor (`[label](url)`,
 * `![alt](url)`, `[label][ref]`) that avoids quadratic regex backtracking on
 * unclosed `[` characters.
 */
function stripMarkdownLinksLinear(input: string): string {
  if (!input.includes('[')) return input;
  const len = input.length;
  const out: string[] = [];
  let i = 0;
  // Monotonic per-line high-water marks for failed closing-delimiter scans so
  // repeated unterminated `[x](` or `[x][` sequences never rescan the same line.
  let noCloseParenUntil = -1;
  let noCloseBracketUntil = -1;

  while (i < len) {
    const isImage = input[i] === '!' && i + 1 < len && input[i + 1] === '[';
    if (!isImage && input[i] !== '[') {
      out.push(input[i]);
      i += 1;
      continue;
    }

    const openBracket = isImage ? i + 1 : i;
    // Scan forward once for the matching `]` without crossing another unescaped `[` or newline.
    let closeBracket = -1;
    for (let j = openBracket + 1; j < len; j += 1) {
      const ch = input[j];
      if (ch === '\\' && j + 1 < len) {
        j += 1;
        continue;
      }
      if (ch === '[' || ch === '\n' || ch === '\r') break;
      if (ch === ']') {
        closeBracket = j;
        break;
      }
    }

    if (closeBracket === -1 || closeBracket + 1 >= len) {
      out.push(input[i]);
      i += 1;
      continue;
    }

    const nextCh = input[closeBracket + 1];
    if ((nextCh === '(' || nextCh === '[') && (isImage || closeBracket > openBracket + 1)) {
      const closingChar = nextCh === '(' ? ')' : ']';
      const scanStart = closeBracket + 2;
      const knownMissingUntil = nextCh === '(' ? noCloseParenUntil : noCloseBracketUntil;
      let closeTarget = -1;
      if (scanStart >= knownMissingUntil) {
        let k = scanStart;
        for (; k < len; k += 1) {
          const ch = input[k];
          if (ch === '\\' && k + 1 < len) {
            k += 1;
            continue;
          }
          if (ch === '\n' || ch === '\r') break;
          if (ch === closingChar) {
            closeTarget = k;
            break;
          }
        }
        if (closeTarget === -1) {
          if (nextCh === '(') {
            noCloseParenUntil = k;
          } else {
            noCloseBracketUntil = k;
          }
        }
      }
      if (closeTarget !== -1) {
        const label = input.slice(openBracket + 1, closeBracket);
        if (isImage || label.length > 0) {
          out.push(label);
          i = closeTarget + 1;
          continue;
        }
      }
    }

    out.push(input[i]);
    i += 1;
  }

  return out.join('');
}

/**
 * Normalize a prose segment (outside fenced code blocks) while preserving
 * inline code spans verbatim so code literals like `` `__init__` `` or
 * `` `[a](b)` `` are never altered by emphasis or link stripping.
 */
function normalizeMarkdownProse(prose: string): string {
  if (!prose) return '';
  let sentinel = '\uE000';
  while (prose.includes(sentinel)) {
    sentinel += '\uE000';
  }
  const endSentinel = '\uE001';
  const codeSpans: string[] = [];

  // Extract CommonMark inline code spans linearly (`code`, ``code``, etc.).
  // Index candidate closers once. Each cursor only advances, including
  // when many distinct delimiter lengths have no closing run.
  const runs = new Map<number, { offsets: number[]; cursor: number }>();
  for (const match of prose.matchAll(/`+/g)) {
    const size = match[0].length;
    const group = runs.get(size);
    if (group) group.offsets.push(match.index);
    else runs.set(size, { offsets: [match.index], cursor: 0 });
  }
  const maskedParts: string[] = [];
  let i = 0;
  const len = prose.length;
  while (i < len) {
    if (prose[i] === '\\' && i + 1 < len && prose[i + 1] === '`') {
      maskedParts.push(prose[i], prose[i + 1]);
      i += 2;
      continue;
    }
    if (prose[i] === '`') {
      let tickCount = 0;
      while (i + tickCount < len && prose[i + tickCount] === '`') {
        tickCount += 1;
      }
      const contentStart = i + tickCount;
      const group = runs.get(tickCount);
      while (group && group.offsets[group.cursor] < contentStart) group.cursor++;
      const closePos = group?.offsets[group.cursor];
      if (closePos !== undefined) {
        let code = prose.slice(contentStart, closePos);
        // CommonMark: strip one leading & trailing space if both present and
        // the span is not entirely spaces.
        if (
          code.length >= 2
          && code.startsWith(' ')
          && code.endsWith(' ')
          && /[^ ]/.test(code)
        ) {
          code = code.slice(1, -1);
        }
        const idx = codeSpans.length;
        codeSpans.push(code);
        maskedParts.push(`${sentinel}${idx}${endSentinel}`);
        i = closePos + tickCount;
        continue;
      }
      maskedParts.push(prose.slice(i, contentStart));
      i = contentStart;
      continue;
    }
    maskedParts.push(prose[i]);
    i += 1;
  }

  const masked = maskedParts.join('');
  const normalized = stripMarkdownLinksLinear(masked)
    // Bold / italic / strikethrough markers (single-line bounded)
    .replace(/\*\*([^*\r\n]+)\*\*/g, '$1')
    .replace(/__([^_\r\n]+)__/g, '$1')
    .replace(/~~([^~\r\n]+)~~/g, '$1')
    .replace(/(^|[^\w*])\*([^*\r\n]+)\*(?!\w)/g, '$1$2')
    .replace(/(^|[^\w_])_([^_\r\n]+)_(?!\w)/g, '$1$2')
    // Leading ATX headings (# Heading) and blockquotes (> quote)
    .replace(/^[ \t]{0,3}#{1,6}[ \t]+/gm, '')
    .replace(/^[ \t]{0,3}>[ \t]?/gm, '')
    // Unescape Markdown backslash escapes
    .replace(/\\([\\`*_{}[\]()#+\-.!~|])/g, '$1');

  if (codeSpans.length === 0) return normalized;

  // Restore inline code literals verbatim in a single linear pass.
  const out: string[] = [];
  let cursor = 0;
  while (cursor < normalized.length) {
    const start = normalized.indexOf(sentinel, cursor);
    if (start === -1) {
      out.push(normalized.slice(cursor));
      break;
    }
    if (start > cursor) {
      out.push(normalized.slice(cursor, start));
    }
    const end = normalized.indexOf(endSentinel, start + sentinel.length);
    if (end === -1) {
      out.push(normalized.slice(start));
      break;
    }
    const idx = Number(normalized.slice(start + sentinel.length, end));
    out.push(Number.isInteger(idx) && idx >= 0 && idx < codeSpans.length
      ? codeSpans[idx]
      : normalized.slice(start, end + endSentinel.length));
    cursor = end + endSentinel.length;
  }
  return out.join('');
}

/**
 * Normalize assistant Markdown into the visible plain text rendered in the
 * message body so indexed occurrence counts match DOM text-node ranges
 * (e.g. `[nginx](https://nginx.org)` -> `nginx`, `**nginx** config` -> `nginx config`),
 * while preserving fenced and inline code literals verbatim (e.g. `__init__`).
 */
export function normalizeMarkdownForSearch(markdown: string): string {
  if (!markdown) return '';
  const lines = markdown.split(/\r?\n/);
  const outputLines: string[] = [];
  let proseBuffer: string[] = [];
  let activeFence: { char: '`' | '~'; length: number } | null = null;

  const flushProse = () => {
    if (proseBuffer.length === 0) return;
    outputLines.push(normalizeMarkdownProse(proseBuffer.join('\n')));
    proseBuffer = [];
  };

  for (const line of lines) {
    if (!activeFence) {
      const openMatch = /^[ \t]{0,3}(`{3,}|~{3,})(.*)$/.exec(line);
      if (openMatch) {
        const fenceChar = openMatch[1][0] as '`' | '~';
        const info = openMatch[2];
        // CommonMark: backtick fence info strings cannot contain backticks.
        if (fenceChar === '~' || !info.includes('`')) {
          flushProse();
          activeFence = { char: fenceChar, length: openMatch[1].length };
          outputLines.push('');
          continue;
        }
      }
      proseBuffer.push(line);
    } else {
      const closeMatch = /^[ \t]{0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
      if (
        closeMatch
        && closeMatch[1][0] === activeFence.char
        && closeMatch[1].length >= activeFence.length
      ) {
        activeFence = null;
        outputLines.push('');
        continue;
      }
      // Preserve fenced code body verbatim without stripping emphasis/headings/links.
      outputLines.push(line);
    }
  }

  flushProse();
  return outputLines.join('\n');
}

/**
 * Extract only the direct user/assistant dialogue text for in-chat search.
 * Intentionally excludes tool calls/results, thinking blocks, agent activities,
 * attachments, and embedded file-offer blocks so search stays focused on the
 * conversation between the user and the AI.
 */
export function extractSearchableDialogueText(
  message: Pick<ChatMessage, 'role' | 'content'> | null | undefined,
): string {
  if (!message) return '';
  if (message.role !== 'user' && message.role !== 'assistant') return '';
  if (typeof message.content !== 'string' || message.content.length === 0) return '';
  if (message.role === 'user') return message.content;
  const { markdown } = splitChatTextFileOffers(message.content, { omitFileBlocks: true });
  return normalizeMarkdownForSearch(markdown);
}

/**
 * Find all occurrences of `rawQuery` across direct user and assistant messages
 * in chronological order.
 */
export function findChatDialogueMatches(
  messages: readonly Pick<ChatMessage, 'id' | 'role' | 'content'>[],
  rawQuery: string,
  options: FindChatDialogueMatchesOptions = {},
): ChatSearchResult {
  if (!rawQuery || !rawQuery.trim()) return EMPTY_RESULT;

  const caseSensitive = options.caseSensitive === true;
  const maxMatches = Math.max(1, options.maxMatches ?? MAX_CHAT_SEARCH_MATCHES);
  const needle = caseSensitive ? rawQuery : rawQuery.toLowerCase();
  const needleLen = needle.length;
  if (needleLen === 0) return EMPTY_RESULT;

  const matches: ChatSearchMatch[] = [];
  const matchCountByMessageId = new Map<string, number>();
  let truncated = false;

  for (const message of messages) {
    if (!message || (message.role !== 'user' && message.role !== 'assistant')) continue;
    const text = extractSearchableDialogueText(message);
    if (!text) continue;

    const haystack = caseSensitive ? text : text.toLowerCase();
    let offset = 0;
    let occurrenceInMessage = 0;

    while (offset <= haystack.length - needleLen) {
      const idx = haystack.indexOf(needle, offset);
      if (idx === -1) break;

      if (matches.length >= maxMatches) {
        truncated = true;
        break;
      }

      matches.push({
        messageId: message.id,
        role: message.role,
        occurrenceInMessage,
        start: idx,
        end: idx + needleLen,
      });
      occurrenceInMessage += 1;
      offset = idx + needleLen;
    }

    if (occurrenceInMessage > 0) {
      matchCountByMessageId.set(message.id, occurrenceInMessage);
    }
    if (truncated) break;
  }

  return {
    matches,
    truncated,
    matchCountByMessageId,
  };
}

/**
 * Advance or rewind the active match index with wrap-around semantics.
 */
export function stepChatSearchIndex(
  currentIndex: number,
  total: number,
  direction: 'next' | 'prev',
): number {
  if (total <= 0) return -1;
  if (currentIndex < 0 || currentIndex >= total) {
    return direction === 'prev' ? total - 1 : 0;
  }
  return direction === 'prev'
    ? (currentIndex - 1 + total) % total
    : (currentIndex + 1) % total;
}

/**
 * Preserve the user's currently focused match across message updates (such as
 * streaming or loading history) when that match still exists.
 */
export function resolveActiveChatSearchIndex(
  previousIndex: number,
  previousMatch: Pick<ChatSearchMatch, 'messageId' | 'occurrenceInMessage'> | null,
  nextMatches: readonly ChatSearchMatch[],
): number {
  if (nextMatches.length === 0) return -1;
  if (previousMatch) {
    const preserved = nextMatches.findIndex(
      (item) =>
        item.messageId === previousMatch.messageId
        && item.occurrenceInMessage === previousMatch.occurrenceInMessage,
    );
    if (preserved !== -1) return preserved;
  }
  if (previousIndex >= 0 && previousIndex < nextMatches.length) {
    return previousIndex;
  }
  return 0;
}
