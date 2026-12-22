import { Copy, FileSymlink, Files, Folder, FolderOpen, Globe2, Monitor, Pencil, Plus, Server, Settings2, Shield } from 'lucide-react';
import React from 'react';
import {
  RdpProtocolIcon,
  SystemRdpClientIcon,
  SystemVncClientIcon,
  VncProtocolIcon,
} from '../icons/RemoteDesktopIcons';

import { useI18n } from '../../application/i18n/I18nProvider';
import { requestOpenDualPaneSftp } from '../../application/state/sftp/sftpDualPaneOpenStore';
import { useSettingsChromeStore } from '../../application/state/settingsChromeStore';
import { sanitizeHost } from '../../domain/host';
import { isPluginHostProtocol } from '../../domain/pluginConnection';
import {
  buildHostForProtocolOverride,
  getAvailableRemoteDesktopProtocols,
  hasCompanionRdp,
  hasCompanionVnc,
  resolveHostDefaultConnectProtocol,
  shouldPromptHostProtocolOnConnect,
  type RemoteDesktopProtocol,
} from '../../domain/remoteDesktop';
import { canOpenDualPaneSftp } from '../../domain/sftpDualPaneOpen';
import type { Host } from '../../types';
import { ContextMenuContent, ContextMenuItem, ContextMenuShortcut } from '../ui/context-menu';
import { collectOwnedPluginMenus, comparePluginMenus, usePluginContributions } from '../../application/state/usePluginContributions';
import { PluginContributionIcon } from '../plugins/PluginContributionIcon';

export interface HostTreeHostContextMenuHandlers {
  onConnect: (host: Host) => void;
  onConnectRemoteDesktop?: (host: Host, protocol: RemoteDesktopProtocol) => void;
  onOpenSystemRemoteDesktop?: (host: Host, protocol: RemoteDesktopProtocol) => void;
  onOpenBrowser?: (host: Host) => void;
  onEditHost?: (host: Host) => void;
  onRenameHost?: (host: Host) => void;
  onDuplicateHost: (host: Host) => void;
  onCopyHostname?: (host: Host) => void;
  onCopyCredentials: (host: Host) => void;
  onDeleteHost: (host: Host) => void;
}

export const OpenDualPaneSftpMenuItem: React.FC<{ host: Host }> = ({ host }) => {
  const { t } = useI18n();
  const { showSftpTab } = useSettingsChromeStore();
  if (!showSftpTab || !canOpenDualPaneSftp(host)) return null;
  return (
    <ContextMenuItem onClick={() => requestOpenDualPaneSftp(host.id)}>
      <Files className="mr-2 h-4 w-4" /> {t('vault.hosts.openSftp')}
    </ContextMenuItem>
  );
};

export const CompanionRemoteDesktopMenuItems: React.FC<{
  host: Host;
  onConnect?: (host: Host) => void;
  onConnectRemoteDesktop?: (host: Host, protocol: RemoteDesktopProtocol) => void;
}> = ({ host, onConnect, onConnectRemoteDesktop }) => {
  const { t } = useI18n();
  const showRdp = Boolean(onConnectRemoteDesktop) && hasCompanionRdp(host);
  const showVnc = Boolean(onConnectRemoteDesktop) && hasCompanionVnc(host);
  const defaultProto = resolveHostDefaultConnectProtocol(host);
  const promptsOnConnect = shouldPromptHostProtocolOnConnect(host);
  const showDirectSsh =
    Boolean(onConnect) &&
    (showRdp || showVnc) &&
    (promptsOnConnect || defaultProto !== 'ssh');
  if (!showRdp && !showVnc && !showDirectSsh) return null;
  return (
    <>
      {showDirectSsh && onConnect && (
        <ContextMenuItem
          onClick={() => {
            const dispatch = buildHostForProtocolOverride(host, 'ssh', host.port || 22);
            onConnect({ ...dispatch.host, connectProtocolBehavior: 'default' });
          }}
        >
          <Shield className="mr-2 h-4 w-4 text-sky-500" /> {t('vault.hosts.connectSsh')}
        </ContextMenuItem>
      )}
      {showRdp && onConnectRemoteDesktop && (promptsOnConnect || defaultProto !== 'rdp') && (
        <ContextMenuItem onClick={() => onConnectRemoteDesktop(host, 'rdp')}>
          <RdpProtocolIcon size={15} className="mr-2 text-blue-500" /> {t('vault.hosts.connectRdp')}
        </ContextMenuItem>
      )}
      {showVnc && onConnectRemoteDesktop && (promptsOnConnect || defaultProto !== 'vnc') && (
        <ContextMenuItem onClick={() => onConnectRemoteDesktop(host, 'vnc')}>
          <VncProtocolIcon size={15} className="mr-2 text-teal-500" /> {t('vault.hosts.connectVnc')}
        </ContextMenuItem>
      )}
    </>
  );
};

export const OpenSystemRemoteDesktopMenuItems: React.FC<{
  host: Host;
  onOpenSystemRemoteDesktop?: (host: Host, protocol: RemoteDesktopProtocol) => void;
}> = ({ host, onOpenSystemRemoteDesktop }) => {
  const { t } = useI18n();
  if (!onOpenSystemRemoteDesktop) return null;
  const protocols = getAvailableRemoteDesktopProtocols(host);
  if (protocols.length === 0) return null;
  return (
    <>
      {protocols.includes('rdp') && (
        <ContextMenuItem onClick={() => onOpenSystemRemoteDesktop(host, 'rdp')}>
          <SystemRdpClientIcon size={15} className="mr-2 text-blue-500/85" /> {t('vault.hosts.openInSystemRdp')}
        </ContextMenuItem>
      )}
      {protocols.includes('vnc') && (
        <ContextMenuItem onClick={() => onOpenSystemRemoteDesktop(host, 'vnc')}>
          <SystemVncClientIcon size={15} className="mr-2 text-teal-500/85" /> {t('vault.hosts.openInSystemVnc')}
        </ContextMenuItem>
      )}
    </>
  );
};

export const OpenHostBrowserMenuItem: React.FC<{ host: Host; onOpenBrowser?: (host: Host) => void }> = ({ host, onOpenBrowser }) => {
  const { t } = useI18n();
  if (!onOpenBrowser || (host.protocol && !['ssh', 'mosh', 'local'].includes(host.protocol))) return null;
  return <ContextMenuItem onClick={() => onOpenBrowser(host)}><Globe2 className="mr-2 h-4 w-4" /> {t('terminal.browser.open')}</ContextMenuItem>;
};

export const HostTreeHostContextMenuContent: React.FC<
  HostTreeHostContextMenuHandlers & { host: Host; enterConnects?: boolean }
> = ({
  host,
  enterConnects,
  onConnect,
  onConnectRemoteDesktop,
  onOpenSystemRemoteDesktop,
  onOpenBrowser,
  onEditHost,
  onRenameHost,
  onDuplicateHost,
  onCopyHostname,
  onCopyCredentials,
  onDeleteHost,
}) => {
  const { t } = useI18n();
  const safeHost = sanitizeHost(host);
  const pluginContributions = usePluginContributions({
    context: {
      'netcatty.surface': 'host/context',
      'host.id': safeHost.id,
      'host.protocol': safeHost.protocol ?? 'ssh',
    },
  });
  const pluginMenus = collectOwnedPluginMenus(pluginContributions.snapshot.plugins)
    .filter((menu) => menu.location === 'host/context' && menu.visible)
    .sort(comparePluginMenus);
  const canCopyHostname = Boolean(onCopyHostname) && !isPluginHostProtocol(safeHost.protocol);

  return (
    <ContextMenuContent>
      <ContextMenuItem shortcut={enterConnects ? 'Enter' : undefined} onClick={() => onConnect(safeHost)}>
        <Monitor className="mr-2 h-4 w-4" /> {t('vault.hosts.connect')}
      </ContextMenuItem>
      <OpenDualPaneSftpMenuItem host={safeHost} />
      <CompanionRemoteDesktopMenuItems
        host={safeHost}
        onConnect={onConnect}
        onConnectRemoteDesktop={onConnectRemoteDesktop}
      />
      <OpenHostBrowserMenuItem host={safeHost} onOpenBrowser={onOpenBrowser} />
      <OpenSystemRemoteDesktopMenuItems
        host={safeHost}
        onOpenSystemRemoteDesktop={onOpenSystemRemoteDesktop}
      />
      {onEditHost && (
        <ContextMenuItem onClick={() => onEditHost(host)}>
          <Settings2 className="mr-2 h-4 w-4" /> {t('terminal.layer.hostTree.editHost')}
        </ContextMenuItem>
      )}
      {onRenameHost && (
        <ContextMenuItem onClick={() => onRenameHost(host)}>
          <Pencil className="mr-2 h-4 w-4" /> {t('common.rename')}
        </ContextMenuItem>
      )}
      <ContextMenuItem onClick={() => onDuplicateHost(host)}>
        <Copy className="mr-2 h-4 w-4" /> {t('action.duplicate')}
      </ContextMenuItem>
      {canCopyHostname ? (
        <ContextMenuItem onClick={() => onCopyHostname?.(host)}>
          <Copy className="mr-2 h-4 w-4" /> {t('terminal.statusbar.copyHostname.label')}
        </ContextMenuItem>
      ) : null}
      <ContextMenuItem onClick={() => onCopyCredentials(host)}>
        <Server className="mr-2 h-4 w-4" /> {t('vault.hosts.copyCredentials')}
      </ContextMenuItem>
      <ContextMenuItem
        onClick={() => onDeleteHost(host)}
        className="text-destructive focus:text-destructive"
      >
        <Server className="mr-2 h-4 w-4" /> {t('action.delete')}
      </ContextMenuItem>
      {pluginMenus.map((menu) => (
        <ContextMenuItem
          key={menu.id}
          disabled={!menu.enabled}
          onClick={(event) => void pluginContributions.executeCommand(event.altKey && menu.alt ? menu.alt : menu.command, { hostId: safeHost.id }, {
            'netcatty.surface': 'host/context',
            'host.id': safeHost.id,
            'host.protocol': safeHost.protocol ?? 'ssh',
          }).catch(() => {})}
        >
          <PluginContributionIcon pluginId={menu.pluginId} icon={menu.icon} className="mr-2" />
          {menu.title}
          {menu.checked && <span className="ml-auto pl-4" aria-hidden="true">✓</span>}
          {menu.shortcut && <ContextMenuShortcut>{menu.shortcut}</ContextMenuShortcut>}
        </ContextMenuItem>
      ))}
    </ContextMenuContent>
  );
};

export interface HostTreeGroupContextMenuHandlers {
  onNewHost?: (groupPath: string) => void;
  onNewGroup: (parentPath?: string) => void;
  onRenameGroup: (groupPath: string) => void;
  onDeleteGroup: (groupPath: string) => void;
  onUnmanageGroup?: (groupPath: string) => void;
}

export const HostTreeGroupContextMenuContent: React.FC<
  HostTreeGroupContextMenuHandlers & { groupPath: string; isManaged: boolean }
> = ({
  groupPath,
  isManaged,
  onNewHost,
  onNewGroup,
  onRenameGroup,
  onDeleteGroup,
  onUnmanageGroup,
}) => {
  const { t } = useI18n();

  return (
    <ContextMenuContent>
      {onNewHost && (
        <ContextMenuItem onClick={() => onNewHost(groupPath)}>
          <Plus className="mr-2 h-4 w-4" /> {t('terminal.layer.hostTree.newHostInGroup')}
        </ContextMenuItem>
      )}
      <ContextMenuItem onClick={() => onNewGroup(groupPath)}>
        <Folder className="mr-2 h-4 w-4" /> {t('vault.hosts.newGroup')}
      </ContextMenuItem>
      <ContextMenuItem onClick={() => onRenameGroup(groupPath)}>
        <FolderOpen className="mr-2 h-4 w-4" /> {t('vault.groups.rename')}
      </ContextMenuItem>
      <ContextMenuItem
        onClick={() => onDeleteGroup(groupPath)}
        className="text-destructive focus:text-destructive"
      >
        <FolderOpen className="mr-2 h-4 w-4" /> {t('vault.groups.delete')}
      </ContextMenuItem>
      {isManaged && onUnmanageGroup && (
        <ContextMenuItem onClick={() => onUnmanageGroup(groupPath)}>
          <FileSymlink className="mr-2 h-4 w-4" /> {t('vault.managedSource.unmanage')}
        </ContextMenuItem>
      )}
    </ContextMenuContent>
  );
};
