/**
 * Non-destructive DOM highlighting & scroll positioning for in-chat search.
 *
 * Uses the CSS Custom Highlight API (`CSS.highlights`) so React-rendered
 * Markdown and syntax-highlighted code blocks are never mutated or re-keyed.
 * Only walks elements explicitly tagged with `data-chat-search-body="true"`,
 * excluding embedded file-offer cards (`[data-chat-text-file]`), thinking
 * blocks, tool call cards, and agent activity strips.
 */

export const CHAT_SEARCH_HIGHLIGHT_NAME = 'netcatty-chat-search';
export const CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME = 'netcatty-chat-search-active';

interface TextSegment {
  node: Text;
  start: number;
  end: number;
}

interface HighlightRegistryLike {
  set(name: string, highlight: unknown): void;
  delete(name: string): boolean;
}

function getCssHighlights(): HighlightRegistryLike | null {
  if (typeof CSS === 'undefined' || !('highlights' in CSS)) return null;
  const registry = (CSS as unknown as { highlights?: HighlightRegistryLike }).highlights;
  return registry ?? null;
}

function createCssHighlight(ranges: Range[]): unknown | null {
  const HighlightCtor = (globalThis as unknown as { Highlight?: new (...items: Range[]) => unknown }).Highlight;
  if (typeof HighlightCtor !== 'function') return null;
  return new HighlightCtor(...ranges);
}

function findSegmentIndex(segments: readonly TextSegment[], offset: number): number {
  let lo = 0;
  let hi = segments.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >>> 1;
    const seg = segments[mid];
    if (offset < seg.start) {
      hi = mid - 1;
    } else if (offset >= seg.end) {
      lo = mid + 1;
    } else {
      return mid;
    }
  }
  return -1;
}

/**
 * Collect DOM `Range` objects for every occurrence of `query` inside a single
 * message dialogue body container.
 */
export function collectBodyTextRanges(
  bodyEl: HTMLElement,
  query: string,
  caseSensitive: boolean,
): Range[] {
  if (!query || !query.trim()) return [];
  const doc = bodyEl.ownerDocument;
  if (!doc || typeof doc.createTreeWalker !== 'function') return [];

  const segments: TextSegment[] = [];
  let combined = '';
  const walker = doc.createTreeWalker(bodyEl, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const parent = node.parentElement;
      if (parent?.closest('[data-chat-text-file]')) {
        return NodeFilter.FILTER_REJECT;
      }
      return node.nodeValue ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
    },
  });

  let current = walker.nextNode();
  while (current) {
    const textNode = current as Text;
    const value = textNode.nodeValue ?? '';
    if (value.length > 0) {
      const start = combined.length;
      combined += value;
      segments.push({ node: textNode, start, end: combined.length });
    }
    current = walker.nextNode();
  }

  if (segments.length === 0) return [];

  const haystack = caseSensitive ? combined : combined.toLowerCase();
  const needle = caseSensitive ? query : query.toLowerCase();
  const needleLen = needle.length;
  if (needleLen === 0) return [];

  const ranges: Range[] = [];
  let searchFrom = 0;

  while (searchFrom <= haystack.length - needleLen) {
    const matchStart = haystack.indexOf(needle, searchFrom);
    if (matchStart === -1) break;
    const matchEnd = matchStart + needleLen;
    const startSegIdx = findSegmentIndex(segments, matchStart);
    const endSegIdx = findSegmentIndex(segments, matchEnd - 1);
    if (startSegIdx !== -1 && endSegIdx !== -1) {
      const startSeg = segments[startSegIdx];
      const endSeg = segments[endSegIdx];
      const range = doc.createRange();
      range.setStart(startSeg.node, matchStart - startSeg.start);
      range.setEnd(endSeg.node, matchEnd - endSeg.start);
      ranges.push(range);
    }
    searchFrom = matchEnd;
  }

  return ranges;
}

export function clearChatSearchHighlights(): void {
  const registry = getCssHighlights();
  if (!registry) return;
  registry.delete(CHAT_SEARCH_HIGHLIGHT_NAME);
  registry.delete(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME);
}

/**
 * Highlight all matches inside `containerEl` and return the active match's DOM
 * `Range` (if currently mounted) so callers can scroll precisely to it.
 */
export function applyChatSearchHighlights(
  containerEl: HTMLElement | null,
  params: {
    query: string;
    caseSensitive: boolean;
    activeMatch: { messageId: string; occurrenceInMessage: number } | null;
  },
): Range | null {
  const { query, caseSensitive, activeMatch } = params;
  if (!containerEl || !query || !query.trim()) {
    clearChatSearchHighlights();
    return null;
  }

  const bodyNodes = containerEl.querySelectorAll<HTMLElement>('[data-chat-search-body="true"]');
  const otherRanges: Range[] = [];
  let activeRange: Range | null = null;

  for (const bodyEl of bodyNodes) {
    const messageId = bodyEl.dataset.chatSearchMessageId ?? '';
    const ranges = collectBodyTextRanges(bodyEl, query, caseSensitive);
    if (ranges.length === 0) continue;

    if (activeMatch && messageId === activeMatch.messageId) {
      const activeIdx = Math.min(
        Math.max(0, activeMatch.occurrenceInMessage),
        ranges.length - 1,
      );
      ranges.forEach((range, idx) => {
        if (idx === activeIdx) {
          activeRange = range;
        } else {
          otherRanges.push(range);
        }
      });
    } else {
      otherRanges.push(...ranges);
    }
  }

  const registry = getCssHighlights();
  if (registry) {
    if (otherRanges.length > 0) {
      const highlight = createCssHighlight(otherRanges);
      if (highlight) registry.set(CHAT_SEARCH_HIGHLIGHT_NAME, highlight);
    } else {
      registry.delete(CHAT_SEARCH_HIGHLIGHT_NAME);
    }

    if (activeRange) {
      const activeHighlight = createCssHighlight([activeRange]);
      if (activeHighlight) registry.set(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME, activeHighlight);
    } else {
      registry.delete(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME);
    }
  }

  return activeRange;
}

/**
 * Scroll the chat viewport so the active match range (or its parent message as
 * fallback) sits comfortably centered inside the scroll container.
 */
export function scrollToChatSearchTarget(
  scrollContainer: HTMLElement | null,
  messageEl: HTMLElement | null,
  activeRange: Range | null,
): void {
  if (activeRange && scrollContainer && typeof activeRange.getBoundingClientRect === 'function') {
    const rangeRect = activeRange.getBoundingClientRect();
    const containerRect = scrollContainer.getBoundingClientRect();
    if ((rangeRect.width > 0 || rangeRect.height > 0) && containerRect.height > 0) {
      const relativeTop = rangeRect.top - containerRect.top + scrollContainer.scrollTop;
      const targetTop = Math.max(
        0,
        relativeTop - containerRect.height / 2 + rangeRect.height / 2,
      );
      scrollContainer.scrollTo({ top: targetTop, behavior: 'smooth' });
      return;
    }
  }
  messageEl?.scrollIntoView({ behavior: 'smooth', block: 'center' });
}
