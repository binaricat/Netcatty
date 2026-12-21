import React, { useCallback, useEffect, useRef } from 'react';
import { ChevronDown, ChevronUp, Search, X } from 'lucide-react';
import { Button } from '../ui/button';
import { Tooltip, TooltipContent, TooltipTrigger } from '../ui/tooltip';
import { cn } from '../../lib/utils';
import { matchesKeyBinding } from '../../domain/models/keyBindings';

export interface ChatSearchBarProps {
  isOpen: boolean;
  /** Bumped when Ctrl/Cmd+F fires while already open to refocus & select text. */
  focusToken: number;
  query: string;
  caseSensitive: boolean;
  activeIndex: number;
  totalMatches: number;
  truncated?: boolean;
  onQueryChange: (value: string) => void;
  onToggleCaseSensitive: () => void;
  onNext: () => void;
  onPrevious: () => void;
  onClose: () => void;
  t: (key: string) => string;
}

export const ChatSearchBar: React.FC<ChatSearchBarProps> = ({
  isOpen,
  focusToken,
  query,
  caseSensitive,
  activeIndex,
  totalMatches,
  truncated = false,
  onQueryChange,
  onToggleCaseSensitive,
  onNext,
  onPrevious,
  onClose,
  t,
}) => {
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!isOpen) return;
    const input = inputRef.current;
    if (!input) return;
    input.focus();
    input.select();
  }, [isOpen, focusToken]);

  const handleKeyDown = useCallback((e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing || e.keyCode === 229) {
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    const isFindNext =
      e.key === 'Enter'
      || e.key === 'F3'
      || matchesKeyBinding(e.nativeEvent, 'Ctrl + G', false)
      || matchesKeyBinding(e.nativeEvent, '⌘ + G', true)
      || matchesKeyBinding(e.nativeEvent, 'Ctrl + Shift + G', false)
      || matchesKeyBinding(e.nativeEvent, '⌘ + Shift + G', true);
    if (isFindNext) {
      e.preventDefault();
      e.stopPropagation();
      if (e.shiftKey) {
        onPrevious();
      } else {
        onNext();
      }
      return;
    }
    if (
      matchesKeyBinding(e.nativeEvent, 'Ctrl + F', false)
      || matchesKeyBinding(e.nativeEvent, '⌘ + F', true)
    ) {
      e.preventDefault();
      e.stopPropagation();
      inputRef.current?.select();
    }
  }, [onClose, onNext, onPrevious]);

  if (!isOpen) return null;

  const hasQuery = query.trim().length > 0;
  const hasMatches = totalMatches > 0;
  const totalLabel = truncated ? `${totalMatches}+` : String(totalMatches);
  const counterText = !hasQuery
    ? ''
    : hasMatches
      ? `${activeIndex + 1} / ${totalLabel}`
      : t('ai.chat.searchNoResults');

  return (
    <div
      data-section="ai-chat-search-bar"
      className="shrink-0 flex items-center gap-1 px-2.5 py-1.5 border-b border-border/50 bg-muted/25"
    >
      <div className="relative flex-1 min-w-0">
        <Search
          size={12}
          className="pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 text-muted-foreground/60"
        />
        <input
          ref={inputRef}
          type="text"
          value={query}
          onChange={(e) => onQueryChange(e.target.value)}
          onKeyDown={handleKeyDown}
          data-chat-search-input=""
          placeholder={t('ai.chat.searchPlaceholder')}
          aria-label={t('ai.chat.searchInChat')}
          className="w-full h-6 pl-6.5 pr-2 text-[11px] rounded-md bg-background/80 border border-border/60 text-foreground placeholder:text-muted-foreground/55 focus:outline-none focus:ring-1 focus:ring-primary/40"
        />
      </div>

      {counterText && (
        <span
          data-chat-search-counter=""
          className={cn(
            'text-[10px] tabular-nums px-1 shrink-0 select-none',
            hasMatches ? 'text-muted-foreground' : 'text-destructive/80',
          )}
        >
          {counterText}
        </span>
      )}

      <div className="flex items-center gap-0.5 shrink-0">
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('ai.chat.searchCaseSensitive')}
              aria-pressed={caseSensitive}
              className={cn(
                'h-6 w-6 rounded-md text-[10px] font-semibold',
                caseSensitive
                  ? 'bg-primary/15 text-primary hover:bg-primary/20'
                  : 'text-muted-foreground/70 hover:text-foreground',
              )}
              onClick={onToggleCaseSensitive}
            >
              Aa
            </Button>
          </TooltipTrigger>
          <TooltipContent>{t('ai.chat.searchCaseSensitive')}</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('ai.chat.searchPrevious')}
              disabled={!hasMatches}
              className="h-6 w-6 rounded-md text-muted-foreground/70 hover:text-foreground disabled:opacity-30"
              onClick={onPrevious}
            >
              <ChevronUp size={13} />
            </Button>
          </TooltipTrigger>
          <TooltipContent>{t('ai.chat.searchPrevious')}</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('ai.chat.searchNext')}
              disabled={!hasMatches}
              className="h-6 w-6 rounded-md text-muted-foreground/70 hover:text-foreground disabled:opacity-30"
              onClick={onNext}
            >
              <ChevronDown size={13} />
            </Button>
          </TooltipTrigger>
          <TooltipContent>{t('ai.chat.searchNext')}</TooltipContent>
        </Tooltip>

        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={t('common.close')}
              className="h-6 w-6 rounded-md text-muted-foreground/70 hover:text-foreground"
              onClick={onClose}
            >
              <X size={13} />
            </Button>
          </TooltipTrigger>
          <TooltipContent>{t('common.close')}</TooltipContent>
        </Tooltip>
      </div>
    </div>
  );
};
