/**
 * Non-destructive DOM highlighting & scroll positioning for in-chat search.
 *
 * Uses the CSS Custom Highlight API (`CSS.highlights`) so React-rendered
 * Markdown and syntax-highlighted code blocks are never mutated or re-keyed.
 * Only walks elements explicitly tagged with `data-chat-search-body="true"`,
 * excluding embedded file-offer cards (`[data-chat-text-file]`), thinking
 * blocks, tool call cards, and agent activity strips.
 */

import { splitChatTextFileOffers } from '../../domain/chatTextFileOffers';

export const CHAT_SEARCH_HIGHLIGHT_NAME = 'netcatty-chat-search';
export const CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME = 'netcatty-chat-search-active';
export const MAX_CHAT_SEARCH_DOM_RANGES = 2_000;

interface ContainerHighlightEntry {
  otherRanges: Range[];
  activeRange: Range | null;
}

const highlightsByContainer = new Map<HTMLElement, ContainerHighlightEntry>();

function syncGlobalCssHighlights(): void {
  const registry = getCssHighlights();
  if (!registry) return;

  const allOther: Range[] = [];
  const allActive: Range[] = [];
  for (const [container, entry] of highlightsByContainer) {
    if (!container.isConnected) {
      highlightsByContainer.delete(container);
      continue;
    }
    // Each container enforces MAX_CHAT_SEARCH_DOM_RANGES independently inside
    // applyChatSearchHighlights so a saturated hidden container can never
    // starve the foreground chat's non-active highlights.
    for (const range of entry.otherRanges) {
      allOther.push(range);
    }
    if (entry.activeRange) {
      allActive.push(entry.activeRange);
    }
  }

  if (allOther.length > 0) {
    const highlight = createCssHighlight(allOther);
    if (highlight) registry.set(CHAT_SEARCH_HIGHLIGHT_NAME, highlight);
  } else {
    registry.delete(CHAT_SEARCH_HIGHLIGHT_NAME);
  }

  if (allActive.length > 0) {
    const activeHighlight = createCssHighlight(allActive);
    if (activeHighlight) registry.set(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME, activeHighlight);
  } else {
    registry.delete(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME);
  }
}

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

interface HighlightInstanceLike {
  add(range: Range): unknown;
}

function createCssHighlight(ranges: readonly Range[]): unknown | null {
  const HighlightCtor = (globalThis as unknown as {
    Highlight?: new () => HighlightInstanceLike;
  }).Highlight;
  if (typeof HighlightCtor !== 'function') return null;
  // Populate incrementally via `.add()` instead of variadic `new Highlight(...ranges)`
  // so large match sets never overflow V8's argument stack limit.
  const highlight = new HighlightCtor();
  for (const range of ranges) {
    highlight.add(range);
  }
  return highlight;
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
  maxRanges = MAX_CHAT_SEARCH_DOM_RANGES,
): Range[] {
  if (!query || !query.trim()) return [];
  const doc = bodyEl.ownerDocument;
  if (!doc || typeof doc.createTreeWalker !== 'function') return [];

  const segments: TextSegment[] = [];
  let combined = '';
  const walker = doc.createTreeWalker(bodyEl, NodeFilter.SHOW_TEXT, {
    acceptNode(node) {
      const parent = node.parentElement;
      if (parent?.closest('[data-chat-text-file], [data-streamdown="code-block"][data-language="netcatty-file"], [data-streamdown="code-block-header"], [data-streamdown="code-block-actions"]')) {
        return NodeFilter.FILTER_REJECT;
      }
      return node.nodeValue ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
    },
  });

  let current = walker.nextNode();
  while (current) {
    const textNode = current as Text;
    const raw = textNode.nodeValue ?? '';
    const value = raw.includes('netcatty-file') && textNode.parentElement?.closest('[data-chat-markdown-fallback]')
      ? splitChatTextFileOffers(raw, { omitFileBlocks: true, preserveOffsets: true }).markdown
      : raw;
    if (value.length > 0) {
      const start = combined.length;
      combined += value;
      segments.push({ node: textNode, start, end: combined.length });
    }
    current = walker.nextNode();
  }

  if (segments.length === 0) return [];

  let haystack = combined;
  let foldedToOrigStart: number[] | null = null;
  let foldedToOrigEnd: number[] | null = null;
  if (!caseSensitive) {
    // Use whole-string `.toLowerCase()` so contextual casing (e.g. Greek final
    // sigma `ΟΣ` -> `ος`) and surrogate pairs match `findChatDialogueMatches`
    // identically. Only build an explicit code-point map when folding changes
    // UTF-16 string length (e.g. `İ` -> `i\u0307`).
    haystack = combined.toLowerCase();
    if (haystack.length !== combined.length) {
      const startMap: number[] = [];
      const endMap: number[] = [];
      let origIdx = 0;
      while (origIdx < combined.length) {
        const cp = combined.codePointAt(origIdx)!;
        const cpLen = cp > 0xffff ? 2 : 1;
        const ch = combined.slice(origIdx, origIdx + cpLen);
        const foldedLen = ch.toLowerCase().length;
        for (let j = 0; j < foldedLen; j += 1) {
          startMap.push(origIdx);
          endMap.push(origIdx + cpLen);
        }
        origIdx += cpLen;
      }
      foldedToOrigStart = startMap;
      foldedToOrigEnd = endMap;
    }
  }

  const needle = caseSensitive ? query : query.toLowerCase();
  const needleLen = needle.length;
  if (needleLen === 0) return [];

  const ranges: Range[] = [];
  let searchFrom = 0;

  while (searchFrom <= haystack.length - needleLen && ranges.length < maxRanges) {
    const matchStart = haystack.indexOf(needle, searchFrom);
    if (matchStart === -1) break;
    const matchEnd = matchStart + needleLen;
    const origStart = foldedToOrigStart ? foldedToOrigStart[matchStart] : matchStart;
    const origEnd = foldedToOrigEnd ? foldedToOrigEnd[matchEnd - 1] : matchEnd;
    const startSegIdx = findSegmentIndex(segments, origStart);
    const endSegIdx = findSegmentIndex(segments, origEnd - 1);
    if (startSegIdx !== -1 && endSegIdx !== -1) {
      const startSeg = segments[startSegIdx];
      const endSeg = segments[endSegIdx];
      const range = doc.createRange();
      range.setStart(startSeg.node, origStart - startSeg.start);
      range.setEnd(endSeg.node, origEnd - endSeg.start);
      ranges.push(range);
    }
    searchFrom = matchEnd;
  }

  return ranges;
}

export function clearChatSearchHighlights(ownerEl?: HTMLElement | null): void {
  if (arguments.length > 0) {
    // An explicit null/undefined owner means the caller's container is not
    // mounted (e.g. an empty chat list); never fall through to global clear.
    if (!ownerEl) return;
    if (!highlightsByContainer.delete(ownerEl)) return;
  } else {
    highlightsByContainer.clear();
  }
  syncGlobalCssHighlights();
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
    clearChatSearchHighlights(containerEl);
    return null;
  }

  const bodyNodes = containerEl.querySelectorAll<HTMLElement>('[data-chat-search-body="true"]');
  const otherRanges: Range[] = [];
  let activeRange: Range | null = null;

  for (const bodyEl of bodyNodes) {
    const messageId = bodyEl.dataset.chatSearchMessageId ?? '';
    const isActiveMessage = Boolean(activeMatch && messageId === activeMatch.messageId);
    const remainingBudget = MAX_CHAT_SEARCH_DOM_RANGES - otherRanges.length;
    if (!isActiveMessage && remainingBudget <= 0) continue;

    const perBodyLimit = isActiveMessage
      ? Math.max(remainingBudget + 1, (activeMatch?.occurrenceInMessage ?? 0) + 1)
      : remainingBudget;
    const ranges = collectBodyTextRanges(bodyEl, query, caseSensitive, perBodyLimit);
    if (ranges.length === 0) continue;

    if (isActiveMessage && activeMatch) {
      const activeIdx = Math.min(
        Math.max(0, activeMatch.occurrenceInMessage),
        ranges.length - 1,
      );
      ranges.forEach((range, idx) => {
        if (idx === activeIdx) {
          activeRange = range;
        } else if (otherRanges.length < MAX_CHAT_SEARCH_DOM_RANGES) {
          otherRanges.push(range);
        }
      });
    } else {
      for (const range of ranges) {
        if (otherRanges.length >= MAX_CHAT_SEARCH_DOM_RANGES) break;
        otherRanges.push(range);
      }
    }
  }

  if (otherRanges.length > 0 || activeRange) {
    highlightsByContainer.set(containerEl, { otherRanges, activeRange });
  } else {
    highlightsByContainer.delete(containerEl);
  }
  syncGlobalCssHighlights();

  return activeRange;
}

function revealRangeInHorizontalScrollers(
  activeRange: Range,
  stopAt: HTMLElement | null,
): void {
  const startNode = activeRange.startContainer;
  let el: HTMLElement | null =
    startNode.nodeType === 1
      ? (startNode as HTMLElement)
      : startNode.parentElement;

  while (el && el !== stopAt) {
    if (el.scrollWidth > el.clientWidth + 1) {
      const rangeRect = activeRange.getBoundingClientRect();
      const elRect = el.getBoundingClientRect();
      if (rangeRect.left < elRect.left || rangeRect.right > elRect.right) {
        const relativeLeft = rangeRect.left - elRect.left + el.scrollLeft;
        const targetLeft = Math.max(
          0,
          relativeLeft - elRect.width / 2 + rangeRect.width / 2,
        );
        if (typeof el.scrollTo === 'function') {
          el.scrollTo({ left: targetLeft, behavior: 'smooth' });
        } else {
          el.scrollLeft = targetLeft;
        }
      }
    }
    el = el.parentElement;
  }
}

/**
 * Scroll the chat viewport so the active match range (or its parent message as
 * fallback) sits comfortably centered inside the scroll container, and also
 * reveal matches clipped inside horizontally scrollable code blocks.
 */
export function scrollToChatSearchTarget(
  scrollContainer: HTMLElement | null,
  messageEl: HTMLElement | null,
  activeRange: Range | null,
): void {
  if (
    activeRange
    && scrollContainer
    && scrollContainer.scrollHeight > scrollContainer.clientHeight
    && typeof activeRange.getBoundingClientRect === 'function'
  ) {
    revealRangeInHorizontalScrollers(activeRange, scrollContainer);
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
  if (activeRange && typeof activeRange.getBoundingClientRect === 'function') {
    revealRangeInHorizontalScrollers(activeRange, scrollContainer);
  }
  messageEl?.scrollIntoView({ behavior: 'smooth', block: 'center' });
}
