import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type React from 'react';
import {
  findChatDialogueMatches,
  resolveActiveChatSearchIndex,
  stepChatSearchIndex,
  type ChatSearchMatch,
} from '../../domain/aiChatSearch';
import type { ChatMessage } from '../../infrastructure/ai/types';
import type { ChatMessageSearchState } from '../../components/ai/ChatMessageList';
import { matchesKeyBinding } from '../../domain/models/keyBindings';

export interface UseChatDialogueSearchOptions {
  messages: readonly ChatMessage[];
  activeSessionId?: string | null;
  parked: boolean;
  showHistory: boolean;
}

export interface UseChatDialogueSearchResult {
  isOpen: boolean;
  focusToken: number;
  query: string;
  caseSensitive: boolean;
  activeIndex: number;
  totalMatches: number;
  truncated: boolean;
  messageSearchState: ChatMessageSearchState | null;
  openSearch: () => void;
  closeSearch: () => void;
  toggleSearch: () => void;
  setQuery: (value: string) => void;
  toggleCaseSensitive: () => void;
  goToNext: () => void;
  goToPrevious: () => void;
  handlePanelKeyDown: (e: React.KeyboardEvent<HTMLDivElement>) => void;
}

const EMPTY_MATCHES: ChatSearchMatch[] = [];
const EMPTY_COUNTS = new Map<string, number>();

export function useChatDialogueSearch({
  messages,
  activeSessionId,
  parked,
  showHistory,
}: UseChatDialogueSearchOptions): UseChatDialogueSearchResult {
  const [isOpen, setIsOpen] = useState(false);
  const [focusToken, setFocusToken] = useState(0);
  const [query, setQueryState] = useState('');
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [activeIndex, setActiveIndex] = useState(-1);
  const [scrollToken, setScrollToken] = useState(0);
  const activeMatchRef = useRef<ChatSearchMatch | null>(null);

  const searchResult = useMemo(
    () => (isOpen
      ? findChatDialogueMatches(messages, query, { caseSensitive })
      : { matches: EMPTY_MATCHES, truncated: false, matchCountByMessageId: EMPTY_COUNTS }),
    [caseSensitive, isOpen, messages, query],
  );

  // Preserve the user's currently focused occurrence across live updates.
  useEffect(() => {
    if (!isOpen) {
      activeMatchRef.current = null;
      setActiveIndex(-1);
      return;
    }
    setActiveIndex((prevIdx) => {
      const nextIdx = resolveActiveChatSearchIndex(
        prevIdx,
        activeMatchRef.current,
        searchResult.matches,
      );
      activeMatchRef.current = nextIdx >= 0 ? searchResult.matches[nextIdx] : null;
      return nextIdx;
    });
  }, [isOpen, searchResult.matches]);

  useEffect(() => {
    if (parked || showHistory) {
      setIsOpen(false);
    }
  }, [parked, showHistory]);

  useEffect(() => {
    setIsOpen(false);
    setActiveIndex(-1);
    activeMatchRef.current = null;
  }, [activeSessionId]);

  const openSearch = useCallback(() => {
    if (parked || showHistory) return;
    setIsOpen(true);
    setFocusToken((token) => token + 1);
  }, [parked, showHistory]);

  const closeSearch = useCallback(() => {
    setIsOpen(false);
    setActiveIndex(-1);
    activeMatchRef.current = null;
  }, []);

  const toggleSearch = useCallback(() => {
    if (isOpen) {
      closeSearch();
    } else {
      openSearch();
    }
  }, [closeSearch, isOpen, openSearch]);

  const setQuery = useCallback((value: string) => {
    setQueryState(value);
    activeMatchRef.current = null;
    setActiveIndex(0);
    setScrollToken((token) => token + 1);
  }, []);

  const toggleCaseSensitive = useCallback(() => {
    setCaseSensitive((prev) => !prev);
    activeMatchRef.current = null;
    setActiveIndex(0);
    setScrollToken((token) => token + 1);
  }, []);

  const step = useCallback((direction: 'next' | 'prev') => {
    const total = searchResult.matches.length;
    if (total === 0) return;
    setActiveIndex((prevIdx) => {
      const nextIdx = stepChatSearchIndex(prevIdx, total, direction);
      activeMatchRef.current = nextIdx >= 0 ? searchResult.matches[nextIdx] : null;
      return nextIdx;
    });
    setScrollToken((token) => token + 1);
  }, [searchResult.matches]);

  const goToNext = useCallback(() => step('next'), [step]);
  const goToPrevious = useCallback(() => step('prev'), [step]);

  const handlePanelKeyDown = useCallback((e: React.KeyboardEvent<HTMLDivElement>) => {
    if (parked || showHistory) return;
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (
      matchesKeyBinding(e.nativeEvent, 'Ctrl + F', false)
      || matchesKeyBinding(e.nativeEvent, '⌘ + F', true)
    ) {
      e.preventDefault();
      e.stopPropagation();
      openSearch();
      return;
    }
    if (isOpen && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeSearch();
    }
  }, [closeSearch, isOpen, openSearch, parked, showHistory]);

  const activeMatch =
    isOpen && activeIndex >= 0 && activeIndex < searchResult.matches.length
      ? searchResult.matches[activeIndex]
      : null;

  const messageSearchState = useMemo<ChatMessageSearchState | null>(
    () => (isOpen && query.trim()
      ? {
          query,
          caseSensitive,
          activeMatch,
          scrollToken,
        }
      : null),
    [activeMatch, caseSensitive, isOpen, query, scrollToken],
  );

  return {
    isOpen,
    focusToken,
    query,
    caseSensitive,
    activeIndex,
    totalMatches: searchResult.matches.length,
    truncated: searchResult.truncated,
    messageSearchState,
    openSearch,
    closeSearch,
    toggleSearch,
    setQuery,
    toggleCaseSensitive,
    goToNext,
    goToPrevious,
    handlePanelKeyDown,
  };
}
