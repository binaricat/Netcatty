import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME,
  CHAT_SEARCH_HIGHLIGHT_NAME,
  MAX_CHAT_SEARCH_DOM_RANGES,
  applyChatSearchHighlights,
  clearChatSearchHighlights,
} from './chatSearchHighlight.ts';

interface FakeRange {
  startContainer?: unknown;
  startOffset?: number;
  endContainer?: unknown;
  endOffset?: number;
  setStart(node: unknown, offset: number): void;
  setEnd(node: unknown, offset: number): void;
}

class FakeHighlight {
  readonly ranges: FakeRange[] = [];
  add(range: FakeRange): void {
    this.ranges.push(range);
  }
}

function makeFakeContainer(messageId: string, text: string): HTMLElement {
  const textNode = {
    nodeValue: text,
    parentElement: { closest: () => null },
  };
  const ownerDocument = {
    createTreeWalker: () => {
      let yielded = false;
      return {
        nextNode: () => {
          if (yielded) return null;
          yielded = true;
          return textNode;
        },
      };
    },
    createRange: (): FakeRange => ({
      setStart(node: unknown, offset: number) {
        this.startContainer = node;
        this.startOffset = offset;
      },
      setEnd(node: unknown, offset: number) {
        this.endContainer = node;
        this.endOffset = offset;
      },
    }),
  };
  const bodyEl = {
    dataset: { chatSearchMessageId: messageId },
    ownerDocument,
  };
  return {
    isConnected: true,
    querySelectorAll: () => [bodyEl],
  } as unknown as HTMLElement;
}

test('applyChatSearchHighlights preserves foreground container budget when another container is saturated', (t) => {
  const registry = new Map<string, FakeHighlight>();
  const globalAny = globalThis as unknown as Record<string, unknown>;
  const prevCss = globalAny.CSS;
  const prevHighlight = globalAny.Highlight;
  const prevNodeFilter = globalAny.NodeFilter;

  globalAny.CSS = { highlights: registry };
  globalAny.Highlight = FakeHighlight;
  globalAny.NodeFilter = { SHOW_TEXT: 4, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 };

  t.after(() => {
    clearChatSearchHighlights();
    globalAny.CSS = prevCss;
    globalAny.Highlight = prevHighlight;
    globalAny.NodeFilter = prevNodeFilter;
  });

  // Container A (e.g. hidden plugin-vault sidebar) saturates its 2,000-range budget.
  const saturatedText = Array.from({ length: MAX_CHAT_SEARCH_DOM_RANGES + 50 }, () => 'hit').join(' ');
  const containerA = makeFakeContainer('vault-msg-1', saturatedText);
  applyChatSearchHighlights(containerA, {
    query: 'hit',
    caseSensitive: false,
    activeMatch: { messageId: 'vault-msg-1', occurrenceInMessage: 0 },
  });

  // Container B (foreground terminal chat) searches for a 2-match query.
  const containerB = makeFakeContainer('term-msg-1', 'hit once and hit twice');
  applyChatSearchHighlights(containerB, {
    query: 'hit',
    caseSensitive: false,
    activeMatch: { messageId: 'term-msg-1', occurrenceInMessage: 0 },
  });

  const otherHighlight = registry.get(CHAT_SEARCH_HIGHLIGHT_NAME);
  const activeHighlight = registry.get(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME);
  assert.ok(otherHighlight, 'expected non-active highlight entry');
  assert.ok(activeHighlight, 'expected active highlight entry');
  assert.equal(
    otherHighlight.ranges.length,
    MAX_CHAT_SEARCH_DOM_RANGES + 1,
    'container B non-active match must not be starved by container A reaching MAX_CHAT_SEARCH_DOM_RANGES',
  );
  assert.equal(activeHighlight.ranges.length, 2, 'both containers active ranges must be preserved');

  // Clearing an explicit null owner (e.g. an empty chat list) must not clear other containers.
  clearChatSearchHighlights(null);
  assert.equal(registry.get(CHAT_SEARCH_HIGHLIGHT_NAME)?.ranges.length, MAX_CHAT_SEARCH_DOM_RANGES + 1);
  assert.equal(registry.get(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME)?.ranges.length, 2);

  // Clearing container A leaves container B intact.
  clearChatSearchHighlights(containerA);
  assert.equal(registry.get(CHAT_SEARCH_HIGHLIGHT_NAME)?.ranges.length, 1);
  assert.equal(registry.get(CHAT_SEARCH_ACTIVE_HIGHLIGHT_NAME)?.ranges.length, 1);
});
