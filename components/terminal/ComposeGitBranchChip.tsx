import { defaultRangeExtractor, useVirtualizer } from '@tanstack/react-virtual';
import { Check, ChevronDown, GitBranch, LoaderCircle, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { useComposeGitBranch, type GitBranchCommandDraft } from '../../application/state/useComposeGitBranch';
import type { TerminalGitHead } from '../../domain/terminalGitHead';
import { Popover, PopoverContent, PopoverTrigger } from '../ui/popover';
import type { ComposeBarTheme } from './TerminalComposeBar';

type Menu = {
  scope: ReturnType<typeof useComposeGitBranch>['scope'];
  root: string;
  branches: readonly string[];
  head?: TerminalGitHead;
  status: 'loading' | 'ready' | 'sending' | 'busy' | 'unavailable';
};

const chipClass = 'flex h-6 min-w-0 max-w-[min(180px,35%)] shrink items-center gap-1.5 rounded border px-2 font-mono text-[11px]';
const branchRowHeight = 32;
const branchViewportHeight = branchRowHeight * 7;

export function ComposeGitBranchChip({ sessionId, theme, onReturnFocus, onDraftCommand, draftPending }: {
  sessionId: string; theme: ComposeBarTheme; onReturnFocus: () => void;
  onDraftCommand: (draft: GitBranchCommandDraft) => boolean;
  draftPending: boolean;
}) {
  const { t } = useI18n();
  const model = useComposeGitBranch(sessionId);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState<number | null>(null);
  const search = useRef<HTMLInputElement>(null);
  const viewport = useRef<HTMLDivElement>(null);
  const outside = useRef(false);
  const composing = useRef(false);
  const submission = useRef<AbortController | null>(null);
  useEffect(() => () => submission.current?.abort(), [model.scope]);
  const listId = useId();
  const head = model.head;
  const current = menu && menu.scope === model.scope && menu.root === head?.worktreeRoot ? menu : null;
  const branches = current?.branches;
  const searchText = query.trim().toLowerCase();
  const filtered = useMemo(() => {
    if (!branches) return [];
    return searchText ? branches.filter(name => name.toLowerCase().includes(searchText)) : branches;
  }, [branches, searchText]);
  const selected = active ?? (filtered.length ? 0 : -1);
  const virtualizer = useVirtualizer({
    count: filtered.length,
    getScrollElement: () => viewport.current,
    estimateSize: () => branchRowHeight,
    overscan: 4,
    rangeExtractor: useCallback(range => {
      const visible = defaultRangeExtractor(range);
      // Keep the combobox's active descendant mounted when scrolling by mouse.
      return selected < 0 || visible.includes(selected) ? visible : [...visible, selected].sort((a, b) => a - b);
    }, [selected]),
  });
  if (!head) return null;

  const text = head.kind === 'branch' ? head.name : head.hash;
  const label = t(head.kind === 'branch' ? 'terminal.gitBranch.current' : 'terminal.gitBranch.detached', { value: text });
  const chipStyle = { backgroundColor: theme.chipBg, borderColor: theme.borderColor, color: theme.resolvedFg };
  const chipContent = <><GitBranch size={12} className="shrink-0" aria-hidden="true" />
    <span className="truncate" dir="auto">{text}</span></>;
  if (!model.canSwitch) {
    return <div data-compose-git-branch role="group" aria-label={label} title={label} className={chipClass} style={chipStyle}>{chipContent}</div>;
  }

  const currentBranch = current?.head?.kind === 'branch' ? current.head.name : null;
  const canSelect = current?.status === 'ready' || current?.status === 'busy';

  function closeMenu() {
    submission.current?.abort();
    setMenu(null);
  }

  function draftDeletion(name: string) {
    if (!current?.head || !canSelect || submission.current || draftPending) return;
    const draft = model.deleteBranchDraft(current.head, name);
    if (draft && onDraftCommand(draft)) closeMenu();
  }

  async function openMenu() {
    if (!head) return;
    outside.current = false;
    composing.current = false;
    setQuery('');
    setActive(null);
    const pending: Menu = { scope: model.scope, root: head.worktreeRoot, branches: [], status: 'loading' };
    setMenu(pending);
    const result = await model.list(head.worktreeRoot);
    setMenu(value => value !== pending ? value : result.kind === 'branches'
      ? { ...pending, status: 'ready', head: result.head, branches: result.branches }
      : { ...pending, status: result.kind });
  }

  async function choose(name: string) {
    if (!current || !canSelect || submission.current) return;
    const request = new AbortController();
    submission.current = request;
    const pending: Menu = { ...current, status: 'sending' };
    setMenu(pending);
    try {
      const result = await model.switchBranch(current.root, name, request.signal);
      if (!request.signal.aborted) {
        setMenu(value => value !== pending ? value : result === 'sent' ? null : { ...pending, status: result });
      }
    } finally {
      submission.current = null;
    }
  }

  return (
    <Popover open={current !== null} onOpenChange={value => { if (value) void openMenu(); else closeMenu(); }}>
      <PopoverTrigger asChild>
        <button type="button" data-compose-git-branch title={label} aria-label={label}
          className={`${chipClass} focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2`}
          style={chipStyle}
          onMouseEnter={event => { event.currentTarget.style.backgroundColor = theme.chipHoverBg; }}
          onMouseLeave={event => { event.currentTarget.style.backgroundColor = theme.chipBg; }}>
          {chipContent}<ChevronDown size={10} className="shrink-0 opacity-60" aria-hidden="true" />
        </button>
      </PopoverTrigger>
      <PopoverContent side="top" align="start" sideOffset={6}
        className="w-[360px] max-w-[calc(100vw-16px)] overflow-hidden p-0"
        style={{ backgroundColor: theme.resolvedBg, borderColor: theme.borderColor, color: theme.resolvedFg }}
        onOpenAutoFocus={event => { event.preventDefault(); search.current?.focus(); }}
        onInteractOutside={() => { outside.current = true; }}
        onCloseAutoFocus={event => { event.preventDefault(); if (!outside.current) onReturnFocus(); }}
        onContextMenu={event => event.stopPropagation()}
        onKeyDown={event => {
          event.stopPropagation();
          if (event.target !== search.current || composing.current || event.nativeEvent.isComposing) return;
          if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            event.preventDefault();
            if (!filtered.length) return;
            const next = Math.max(0, Math.min(filtered.length - 1, selected + (event.key === 'ArrowDown' ? 1 : -1)));
            setActive(next);
            virtualizer.scrollToIndex(next, { align: 'auto' });
          } else if (event.key === 'Enter') {
            event.preventDefault();
            if (filtered[selected]) void choose(filtered[selected]);
          }
        }}>
        <div className="border-b px-3 py-2" style={{ borderColor: theme.borderColor }}>
          <input ref={search} value={query} onChange={event => {
            setQuery(event.target.value);
            setActive(null);
            if (viewport.current) viewport.current.scrollTop = 0;
          }}
            role="combobox" aria-autocomplete="list" aria-expanded="true" aria-controls={listId}
            aria-haspopup="grid" aria-activedescendant={filtered[selected] ? `${listId}-${selected}` : undefined}
            aria-label={t('terminal.gitBranch.search')} placeholder={t('terminal.gitBranch.search')}
            className="w-full bg-transparent text-xs outline-none placeholder:opacity-60"
            onCompositionStart={() => { composing.current = true; }}
            onCompositionEnd={() => { composing.current = false; }} />
        </div>
        <div ref={viewport} id={listId} role="grid" aria-label={t('terminal.gitBranch.branches')}
          aria-rowcount={filtered.length} aria-colcount={2}
          className="overflow-y-auto overscroll-contain" style={{ maxHeight: branchViewportHeight }}
          aria-busy={current?.status === 'loading' || current?.status === 'sending'}>
          <div role="presentation" style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
            {virtualizer.getVirtualItems().map(({ index, start, size }) => {
              const name = filtered[index];
              return (
                <div key={name} role="row" aria-rowindex={index + 1}
                  className="absolute inset-x-0 flex items-center pr-2 font-mono text-xs"
                  style={{ top: start, height: size, backgroundColor: index === selected ? theme.chipHoverBg : undefined }}>
                  <div id={`${listId}-${index}`} role="gridcell" aria-selected={name === currentBranch}
                    aria-disabled={!canSelect} title={name}
                    className="flex h-full min-w-0 flex-1 items-center gap-2 px-3"
                    style={{ cursor: canSelect ? 'pointer' : undefined }}
                    onPointerMove={() => {
                      if (search.current === document.activeElement) setActive(index);
                    }} onMouseDown={event => event.preventDefault()}
                    onClick={() => { void choose(name); }}>
                    <span className="w-3 shrink-0" aria-hidden="true">{name === currentBranch && <Check size={12} />}</span>
                    <span className="min-w-0 truncate" dir="auto">{name}</span>
                  </div>
                  <div role="gridcell" className="w-6 shrink-0">
                    {name !== currentBranch && (
                      <button type="button" disabled={!canSelect || draftPending} tabIndex={index === selected ? 0 : -1}
                        className="flex size-6 items-center justify-center rounded opacity-70 hover:opacity-100 focus-visible:outline focus-visible:outline-1 disabled:opacity-30"
                        aria-label={t('terminal.gitBranch.draftDelete', { value: name })}
                        title={t('terminal.gitBranch.draftDelete', { value: name })}
                        onFocus={() => setActive(index)} onClick={() => draftDeletion(name)}>
                        <Trash2 size={12} aria-hidden="true" />
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
        {current?.status === 'loading' ? (
          <p className="flex items-center gap-2 px-3 py-2 text-xs" role="status">
            <LoaderCircle size={12} className="animate-spin" aria-hidden="true" />
            {t('terminal.gitBranch.loading')}
          </p>
        ) : current?.status === 'busy' || current?.status === 'unavailable' ? (
          <div className="max-h-32 overflow-y-auto px-3 py-2 text-xs" role="alert">
            {t(current.status === 'busy' ? 'terminal.directory.busy' : 'terminal.gitBranch.unavailable')}
          </div>
        ) : canSelect && !filtered.length && (
          <p className="px-3 py-2 text-xs" role="status" style={{ color: theme.mutedFg }}>
            {t(query.trim() ? 'terminal.gitBranch.noMatches' : 'terminal.gitBranch.empty')}
          </p>
        )}
      </PopoverContent>
    </Popover>
  );
}
