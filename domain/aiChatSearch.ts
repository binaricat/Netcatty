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
 * Normalize assistant Markdown into the visible plain text rendered in the
 * message body so indexed occurrence counts match DOM text-node ranges
 * (e.g. `[nginx](https://nginx.org)` -> `nginx`, `**nginx** config` -> `nginx config`).
 */
export function normalizeMarkdownForSearch(markdown: string): string {
  if (!markdown) return '';
  return markdown
    // Strip fenced code block markers (```lang / ~~~lang) while preserving code body.
    .replace(/^[ \t]*(?:```|~~~)[^\r\n]*$/gm, '')
    // Images: ![alt](url) -> alt
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    // Links: [label](url) -> label
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    // Reference-style links: [label][ref] -> label
    .replace(/\[([^\]]+)\]\[[^\]]*\]/g, '$1')
    // Inline code: `code` -> code
    .replace(/`([^`\r\n]+)`/g, '$1')
    // Bold / italic / strikethrough markers
    .replace(/(\*\*|__)(?=\S)(.+?)(?<=\S)\1/g, '$2')
    .replace(/~~(?=\S)(.+?)(?<=\S)~~/g, '$1')
    .replace(/(^|[^\w*])\*(?=\S)([^*\r\n]+?)(?<=\S)\*(?!\w)/g, '$1$2')
    .replace(/(^|[^\w_])_(?=\S)([^_\r\n]+?)(?<=\S)_(?!\w)/g, '$1$2')
    // Leading ATX headings (# Heading) and blockquotes (> quote)
    .replace(/^[ \t]{0,3}#{1,6}[ \t]+/gm, '')
    .replace(/^[ \t]{0,3}>[ \t]?/gm, '')
    // Unescape Markdown backslash escapes
    .replace(/\\([\\`*_{}[\]()#+\-.!~|])/g, '$1');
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
