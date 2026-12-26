import React from 'react';

import type { useI18n } from '../../application/i18n/I18nProvider';
import type { Host, TerminalSession } from '../../types';
import { BoundMenuShortcut } from '../ui/BoundMenuShortcut';
import { ContextMenuContent, ContextMenuItem } from '../ui/context-menu';

type TranslateFn = ReturnType<typeof useI18n>['t'];

interface SessionTabContextMenuContentProps {
  sessionId: string;
  closeShortcutAction?: 'closeTab' | 'closeSession';
  onCloseSession: (sessionId: string) => void;
  onCopySession?: (sessionId: string) => void;
  /** Duplicate the session with a brand-new connection (fresh auth, e.g. a new bastion login). */
  onDuplicateSession?: (sessionId: string) => void;
  onCopySessionToNewWindow?: (sessionId: string) => void;
  onConvertSessionToWorkspace?: (sessionId: string, mode?: 'workspace' | 'layout-only') => void;
  /** Move this live session into its own window (no reconnect). */
  onMoveSessionToNewWindow?: (sessionId: string) => void;
  onDetachSession?: (sessionId: string) => void;
  onReconnectSession: (sessionId: string) => void;
  sessionStatus: TerminalSession['status'];
  reconnectActive?: boolean;
  onRenameSession: (sessionId: string) => void;
  /** Vault host for this session; omit edit when missing (e.g. local shell). */
  editHost?: Host;
  onEditHost?: (host: Host) => void;
  renderBulkCloseItems?: (anchorId: string) => React.ReactNode;
  t: TranslateFn;
}

export function SessionTabContextMenuContent({
  sessionId,
  closeShortcutAction,
  onCloseSession,
  onCopySession,
  onDuplicateSession,
  onCopySessionToNewWindow,
  onMoveSessionToNewWindow,
  onConvertSessionToWorkspace,
  onDetachSession,
  onReconnectSession,
  sessionStatus,
  reconnectActive = false,
  onRenameSession,
  editHost,
  onEditHost,
  renderBulkCloseItems,
  t,
}: SessionTabContextMenuContentProps) {
  return (
    <ContextMenuContent>
      {onCopySession && (
        <ContextMenuItem onClick={() => onCopySession(sessionId)}>
          {t('tabs.copyTab')}
        </ContextMenuItem>
      )}
      {onCopySessionToNewWindow && (
        <ContextMenuItem onClick={() => onCopySessionToNewWindow(sessionId)}>
          {t('tabs.copyTabToNewWindow')}
        </ContextMenuItem>
      )}
      {onConvertSessionToWorkspace && (
        <>
          <ContextMenuItem onClick={() => onConvertSessionToWorkspace(sessionId)}>
            {t('tabs.convertToWorkspace')}
          </ContextMenuItem>
          <ContextMenuItem onClick={() => onConvertSessionToWorkspace(sessionId, 'layout-only')}>
            {t('tabs.convertToLayoutOnlySplit')}
          </ContextMenuItem>
        </>
      )}
      {onMoveSessionToNewWindow && (
        <ContextMenuItem
          disabled={sessionStatus !== 'connected'}
          onClick={() => onMoveSessionToNewWindow(sessionId)}
        >
          {t('tabs.moveTabToNewWindow')}
        </ContextMenuItem>
      )}
      {onDuplicateSession && (
        <ContextMenuItem onClick={() => onDuplicateSession(sessionId)}>
          {t('tabs.duplicateSession')}
        </ContextMenuItem>
      )}
      {onDetachSession && (
        <ContextMenuItem onClick={() => onDetachSession(sessionId)}>
          {t('terminal.menu.detach')}
        </ContextMenuItem>
      )}
      <ContextMenuItem onClick={() => onRenameSession(sessionId)}>
        {t('common.rename')}
      </ContextMenuItem>
      {editHost && onEditHost && (
        <ContextMenuItem onClick={() => onEditHost(editHost)}>
          {t('terminal.layer.hostTree.editHost')}
        </ContextMenuItem>
      )}
      <ContextMenuItem
        disabled={isSessionReconnectDisabled(sessionStatus, reconnectActive)}
        onClick={() => onReconnectSession(sessionId)}
      >
        {t('terminal.menu.reconnect')}
      </ContextMenuItem>
      <ContextMenuItem className="text-destructive" onClick={() => onCloseSession(sessionId)}>
        {t('common.close')}
        {closeShortcutAction && <BoundMenuShortcut action={closeShortcutAction} />}
      </ContextMenuItem>
      {renderBulkCloseItems?.(sessionId)}
    </ContextMenuContent>
  );
}

export const isSessionReconnectDisabled = (
  status: TerminalSession['status'],
  reconnectActive = false,
): boolean => (
  status === 'connecting' || reconnectActive
);
