import React from 'react';
import { ListOrdered, Paperclip, Pencil, Play, Trash2, X } from 'lucide-react';
import type { QueuedChatMessage } from '../../domain/aiMidTurnDelivery';
import { Tooltip, TooltipContent, TooltipTrigger } from '../ui/tooltip';

interface ChatMessageQueueBarProps {
  items: readonly QueuedChatMessage[];
  isStreaming: boolean;
  isSending?: boolean;
  isPaused: boolean;
  onEditItem: (messageId: string) => void;
  onRemoveItem: (messageId: string) => void;
  onClearAll: () => void;
  onSendNextNow?: () => void;
  t: (key: string) => string;
}

/** 聊天输入框上方的待发送/待插嘴消息队列条，支持单条重编辑、取消与清空 */
export const ChatMessageQueueBar: React.FC<ChatMessageQueueBarProps> = ({
  items,
  isStreaming,
  isSending = false,
  isPaused,
  onEditItem,
  onRemoveItem,
  onClearAll,
  onSendNextNow,
  t,
}) => {
  if (items.length === 0) return null;

  const headerTitle = isStreaming
    ? t('ai.midTurn.queueTitleActive').replace('{count}', String(items.length))
    : isPaused
      ? t('ai.midTurn.queueTitlePaused').replace('{count}', String(items.length))
      : t('ai.midTurn.queueTitleIdle').replace('{count}', String(items.length));

  return (
    <div
      data-testid="ai-chat-message-queue"
      className="mx-4 mb-2 rounded-xl border border-border/60 bg-muted/25 dark:bg-white/[0.03] px-2.5 py-2 text-[11px]"
    >
      <div className="mb-1.5 flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 text-muted-foreground">
          <ListOrdered size={12} className="shrink-0 text-primary/80" aria-hidden="true" />
          <span className="truncate font-medium text-foreground/85">{headerTitle}</span>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {!isStreaming && onSendNextNow && (
            <Tooltip>
              <TooltipTrigger asChild>
                <button
                  type="button"
                  disabled={isSending}
                  onClick={onSendNextNow}
                  className="inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] font-medium text-primary hover:bg-primary/10 transition-colors cursor-pointer disabled:opacity-45 disabled:pointer-events-none"
                  aria-label={t('ai.midTurn.queueSendNext')}
                >
                  <Play size={10} aria-hidden="true" />
                  <span>{t('ai.midTurn.queueSendNext')}</span>
                </button>
              </TooltipTrigger>
              <TooltipContent>{t('ai.midTurn.queueSendNextTooltip')}</TooltipContent>
            </Tooltip>
          )}
          <Tooltip>
            <TooltipTrigger asChild>
              <button
                type="button"
                onClick={onClearAll}
                className="inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] text-muted-foreground hover:bg-destructive/10 hover:text-destructive transition-colors cursor-pointer"
                aria-label={t('ai.midTurn.queueClearAll')}
              >
                <Trash2 size={10} aria-hidden="true" />
                <span>{t('ai.midTurn.queueClearAll')}</span>
              </button>
            </TooltipTrigger>
            <TooltipContent>{t('ai.midTurn.queueClearAllTooltip')}</TooltipContent>
          </Tooltip>
        </div>
      </div>

      <ul className="max-h-36 space-y-1 overflow-y-auto pr-0.5">
        {items.map((item, index) => {
          const previewText = item.text.trim()
            || item.attachments.find((file) => file.vaultNoteTitle)?.vaultNoteTitle
            || item.attachments.find((file) => file.filename)?.filename
            || t('ai.midTurn.queueAttachmentOnly');
          const statusLabel = item.deliveryState === 'pending-steer'
            ? t('ai.midTurn.badgePendingSteer')
            : item.deliveryState === 'steer-fallback'
              ? t('ai.midTurn.badgeSteerFallback')
              : null;

          return (
            <li
              key={item.id}
              data-testid={`ai-queued-item-${item.id}`}
              className="group flex items-center gap-1.5 rounded-lg border border-border/35 bg-background/60 px-2 py-1 transition-colors hover:bg-background/90"
            >
              <span className="shrink-0 font-mono text-[10px] text-muted-foreground/60">
                {index + 1}.
              </span>
              {statusLabel && (
                <span
                  className={
                    item.deliveryState === 'pending-steer'
                      ? 'shrink-0 rounded bg-primary/12 px-1 py-0.5 text-[10px] font-medium text-primary'
                      : 'shrink-0 rounded bg-amber-500/15 px-1 py-0.5 text-[10px] font-medium text-amber-600 dark:text-amber-400'
                  }
                >
                  {statusLabel}
                </span>
              )}
              <span
                className="min-w-0 flex-1 truncate text-foreground/85"
                title={previewText}
              >
                {previewText}
              </span>
              {item.attachments.length > 0 && (
                <span
                  className="inline-flex shrink-0 items-center gap-0.5 text-[10px] text-muted-foreground/75"
                  title={t('ai.midTurn.queueAttachmentsCount').replace('{count}', String(item.attachments.length))}
                >
                  <Paperclip size={10} aria-hidden="true" />
                  <span>{item.attachments.length}</span>
                </span>
              )}
              <div className="flex shrink-0 items-center gap-0.5">
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      type="button"
                      onClick={() => onEditItem(item.id)}
                      className="inline-flex h-5 w-5 items-center justify-center rounded text-muted-foreground/55 group-hover:text-muted-foreground hover:bg-muted/60 hover:text-foreground transition-colors cursor-pointer"
                      aria-label={t('ai.midTurn.queueEditItem')}
                    >
                      <Pencil size={11} aria-hidden="true" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent>{t('ai.midTurn.queueEditItem')}</TooltipContent>
                </Tooltip>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <button
                      type="button"
                      onClick={() => onRemoveItem(item.id)}
                      className="inline-flex h-5 w-5 items-center justify-center rounded text-muted-foreground/55 group-hover:text-muted-foreground hover:bg-destructive/10 hover:text-destructive transition-colors cursor-pointer"
                      aria-label={t('ai.midTurn.queueRemoveItem')}
                    >
                      <X size={11} aria-hidden="true" />
                    </button>
                  </TooltipTrigger>
                  <TooltipContent>{t('ai.midTurn.queueRemoveItem')}</TooltipContent>
                </Tooltip>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
};
