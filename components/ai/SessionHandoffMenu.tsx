/**
 * SessionHandoffMenu - Dropdown button for generating a handoff summary,
 * starting a linked new chat draft, and optionally saving/opening a linked
 * Vault Note.
 */

import { ArrowRightLeft, BookOpen, FilePlus2, Loader2, Sparkles } from 'lucide-react';
import React from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import type { AISession } from '../../infrastructure/ai/types';
import { Button } from '../ui/button';
import {
  Dropdown,
  DropdownContent,
  DropdownTrigger,
} from '../ui/dropdown';
import { Tooltip, TooltipContent, TooltipTrigger } from '../ui/tooltip';

interface SessionHandoffMenuProps {
  session: AISession | null;
  busy?: boolean;
  disabled?: boolean;
  onHandoffToNewChat: () => void;
  onSaveHandoffNote?: () => void;
  onOpenVaultNote?: (noteId: string) => void;
  className?: string;
}

const SessionHandoffMenu: React.FC<SessionHandoffMenuProps> = ({
  session,
  busy = false,
  disabled = false,
  onHandoffToNewChat,
  onSaveHandoffNote,
  onOpenVaultNote,
  className,
}) => {
  const { t } = useI18n();
  const hasMessages = Boolean(session && session.messages.length > 0);
  const linkedNoteId = session?.handoffSummary?.noteId;

  return (
    <Dropdown>
      <Tooltip>
        <TooltipTrigger asChild>
          <DropdownTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              aria-label={t('ai.chat.handoffMenu')}
              className={className ?? 'h-7 w-7 rounded-md text-muted-foreground/70 hover:bg-accent/60 hover:text-foreground'}
              disabled={!hasMessages || disabled || busy}
            >
              {busy ? <Loader2 size={13} className="animate-spin" /> : <ArrowRightLeft size={13} />}
            </Button>
          </DropdownTrigger>
        </TooltipTrigger>
        <TooltipContent>{t('ai.chat.handoffMenu')}</TooltipContent>
      </Tooltip>
      <DropdownContent
        align="end"
        sideOffset={6}
        className="w-56 rounded-xl border border-border/60 bg-popover p-1.5 text-popover-foreground shadow-lg supports-[backdrop-filter]:bg-popover/95 supports-[backdrop-filter]:backdrop-blur-sm"
      >
        <div className="px-2 py-1 text-[10px] font-medium uppercase tracking-[0.16em] text-muted-foreground/70">
          {t('ai.chat.handoffMenu')}
        </div>
        <button
          type="button"
          disabled={!hasMessages || disabled || busy}
          onClick={onHandoffToNewChat}
          className="w-full flex items-center gap-2 px-2 py-1.5 text-left text-[13px] rounded-lg transition-colors cursor-pointer hover:bg-accent hover:text-accent-foreground disabled:pointer-events-none disabled:opacity-50"
        >
          <Sparkles size={13} className="shrink-0 text-primary/80" />
          <span className="truncate">{t('ai.chat.handoffToNewChat')}</span>
        </button>
        {onSaveHandoffNote && (
          <button
            type="button"
            disabled={!hasMessages || disabled || busy}
            onClick={onSaveHandoffNote}
            className="w-full flex items-center gap-2 px-2 py-1.5 text-left text-[13px] rounded-lg transition-colors cursor-pointer hover:bg-accent hover:text-accent-foreground disabled:pointer-events-none disabled:opacity-50"
          >
            <FilePlus2 size={13} className="shrink-0 text-muted-foreground" />
            <span className="truncate">
              {linkedNoteId ? t('ai.chat.handoffUpdateNote') : t('ai.chat.handoffSaveNote')}
            </span>
          </button>
        )}
        {linkedNoteId && onOpenVaultNote && (
          <button
            type="button"
            onClick={() => onOpenVaultNote(linkedNoteId)}
            className="w-full flex items-center gap-2 px-2 py-1.5 text-left text-[13px] rounded-lg transition-colors cursor-pointer hover:bg-accent hover:text-accent-foreground"
          >
            <BookOpen size={13} className="shrink-0 text-muted-foreground" />
            <span className="truncate">{t('ai.chat.handoffOpenNote')}</span>
          </button>
        )}
      </DropdownContent>
    </Dropdown>
  );
};

export default React.memo(SessionHandoffMenu);
