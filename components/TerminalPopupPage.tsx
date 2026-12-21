import { setupVaultAgentBridge } from "../infrastructure/ai/vaultAgentBridgeClient";
import { Copy, Minus, Square, Unplug, X } from 'lucide-react';
import React, { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { I18nProvider, useI18n } from '../application/i18n/I18nProvider';
import { MultilinePasteConfirmHost } from './terminal/MultilinePasteConfirmDialog';
import { useTerminalPopupWindow } from '../application/state/useTerminalPopupWindow';
import { useVaultState } from '../application/state/useVaultState';
import { publishVaultSnapshot } from '../application/state/vaultSnapshotStore';
import { useWindowControls } from '../application/state/useWindowControls';
import {
  shouldCloseTerminalPopupOnExit,
  shouldRevealTerminalPopupOnExit,
} from '../application/state/resolveTerminalSessionExitIntent';
import { upsertKnownHost } from '../domain/knownHosts';
import { isPluginHostProtocol, sanitizePluginConnection } from '../domain/pluginConnection';
import {
  isRemoteDesktopProtocol,
  resolveRemoteDesktopConnectionSpec,
  sanitizeRdpConfig,
  sanitizeVncConfig,
  type RemoteDesktopProtocol,
} from '../domain/remoteDesktop';
import { selectConnectionLogForTerminalDataCapture } from '../domain/connectionLog';
import { getConnectionLogsSnapshot } from '../application/state/connectionLogsStore';
import { getSystemUserHostInfo } from '../application/state/remoteDesktopLogActions';
import { captureClosingTerminalSessions } from '../application/state/terminalSessionCloseCapture';
import type { ResolveDefaultLocalShellContext } from '../domain/localShellHost';
import {
  resolveEffectiveTerminalHost,
  resolveTerminalChainHosts,
  resolveTerminalSessionHost,
} from '../domain/terminalHostResolution';
import type { TerminalPopupPayload } from '../domain/systemManager/types';
import type { GroupConfig, Host, ProxyProfile, TerminalTheme } from '../domain/models';
import type { KnownHost } from '../types';
import { getEffectiveKnownHosts } from '../infrastructure/syncHelpers';
import { detectLocalOs } from '../lib/localShell';
import { useDefaultLocalShellContext } from '../lib/useDiscoveredShells';
import { cn } from '../lib/utils';
import type { AppLockGateRenderContext } from './AppLockGate';
import { PluginAuthenticationHost } from './plugins/PluginAuthenticationHost';

const Terminal = lazy(() => import('./Terminal'));
const LazyRemoteDesktopPane = lazy(() => import('./remoteDesktop/RemoteDesktopPane'));

const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
const POPUP_STARTUP_REVEAL_EXTRA_DELAY_MS = 900;
const POPUP_STARTUP_REVEAL_MIN_DELAY_MS = 1500;
const POPUP_STARTUP_REVEAL_MAX_DELAY_MS = 12000;

type PopupThemeVars = React.CSSProperties & Record<string, string>;
type SettingsState = AppLockGateRenderContext["settings"];

const buildPopupThemeVars = (theme: TerminalTheme): PopupThemeVars => {
  const { colors } = theme;
  return {
    '--terminal-popup-bg': colors.background,
    '--terminal-popup-fg': colors.foreground,
    '--terminal-popup-muted': colors.foreground,
    '--terminal-popup-accent': colors.cursor,
    '--terminal-popup-control-hover': `color-mix(in srgb, ${colors.foreground} 10%, transparent)`,
  };
};

function TerminalPopupWindowControls({ mac, onClose }: { mac: boolean; onClose: () => void }) {
  const { minimize, maximize, isMaximized: fetchIsMaximized } = useWindowControls();
  const [isWindowMaximized, setIsWindowMaximized] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void fetchIsMaximized().then((value) => {
      if (!cancelled) setIsWindowMaximized(!!value);
    });
    const handleResize = () => {
      void fetchIsMaximized().then((value) => setIsWindowMaximized(!!value));
    };
    window.addEventListener('resize', handleResize);
    return () => {
      cancelled = true;
      window.removeEventListener('resize', handleResize);
    };
  }, [fetchIsMaximized]);

  const handleMaximize = async () => {
    const value = await maximize();
    setIsWindowMaximized(!!value);
  };

  if (mac) return null;

  const buttonClass =
    'app-no-drag flex h-10 w-11 items-center justify-center text-[color:var(--terminal-popup-muted)] transition-colors hover:bg-[color:var(--terminal-popup-control-hover)] hover:text-[color:var(--terminal-popup-fg)]';

  return (
    <div className="app-no-drag ml-auto flex h-10 shrink-0 items-center">
      <button type="button" onClick={() => void minimize()} className={buttonClass} aria-label="Minimize">
        <Minus size={15} />
      </button>
      <button type="button" onClick={() => void handleMaximize()} className={buttonClass} aria-label={isWindowMaximized ? 'Restore' : 'Maximize'}>
        {isWindowMaximized ? <Copy size={14} /> : <Square size={13} />}
      </button>
      <button
        type="button"
        onClick={onClose}
        className="app-no-drag flex h-10 w-11 items-center justify-center text-[color:var(--terminal-popup-fg)] opacity-80 transition-colors hover:bg-[color:var(--terminal-popup-control-hover)] hover:opacity-100"
        aria-label="Close"
      >
        <X size={16} />
      </button>
    </div>
  );
}

function TerminalPopupSpinner() {
  return (
    <div className="h-full flex-1 flex items-center justify-center bg-[color:var(--terminal-popup-bg)] text-[color:var(--terminal-popup-fg)]">
      <svg
        width="28"
        height="28"
        viewBox="0 0 28 28"
        aria-label="Loading"
        className="opacity-80"
      >
        <circle
          cx="14"
          cy="14"
          r="11"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          opacity="0.18"
        />
        <path
          d="M25 14a11 11 0 0 0-11-11"
          fill="none"
          stroke="currentColor"
          strokeLinecap="round"
          strokeWidth="2"
        >
          <animateTransform
            attributeName="transform"
            dur="0.75s"
            from="0 14 14"
            repeatCount="indefinite"
            to="360 14 14"
            type="rotate"
          />
        </path>
      </svg>
    </div>
  );
}

function TerminalPopupBlank() {
  return (
    <div className="h-full flex-1 bg-[color:var(--terminal-popup-bg)]" />
  );
}

function TerminalPopupStartupError({
  message,
  closeLabel,
  onClose,
}: {
  message: string;
  closeLabel: string;
  onClose: () => void;
}) {
  return (
    <div className="flex-1 flex flex-col items-center justify-center bg-[color:var(--terminal-popup-bg)] px-6 text-center text-[color:var(--terminal-popup-fg)]">
      <Unplug size={24} className="mb-3 opacity-45" />
      <div className="max-w-[300px] text-xs leading-5 opacity-70">{message}</div>
      <button
        type="button"
        onClick={onClose}
        className="app-no-drag mt-4 h-7 rounded px-3 text-[11px] opacity-70 transition-colors hover:bg-[color:var(--terminal-popup-control-hover)] hover:opacity-100"
      >
        {closeLabel}
      </button>
    </div>
  );
}

function TerminalPopupTitleIcon({ icon }: { icon: TerminalPopupPayload['icon'] }) {
  if (!icon) return null;
  if (icon.kind !== 'image' || !icon.src) return null;
  return (
    <span
      className="pointer-events-none ml-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-[3px]"
      style={{
        backgroundColor: icon.backgroundColor ?? 'transparent',
      }}
    >
      <img
        src={icon.src}
        alt={icon.alt ?? ''}
        width={11}
        height={11}
        className="max-h-[11px] max-w-[11px] rounded-[2px] object-contain"
        draggable={false}
      />
    </span>
  );
}

function resolveHostProtocolFromSourceSession(
  source: TerminalPopupPayload['sourceSession'],
  attachExistingSession: boolean,
): Host['protocol'] {
  if (
    source.protocol === 'local' ||
    source.protocol === 'telnet' ||
    isRemoteDesktopProtocol(source.protocol) ||
    isPluginHostProtocol(source.protocol) ||
    (attachExistingSession && source.protocol === 'serial')
  ) {
    return source.protocol;
  }
  return 'ssh';
}

function applySourceSessionConnectionOverrides(
  host: Host,
  source: TerminalPopupPayload['sourceSession'],
  attachExistingSession: boolean,
): Host {
  // Companion RDP/VNC sessions tunnel over the underlying SSH host; preserve
  // the host's primary protocol, SSH port, and SSH credentials while merging
  // sanitized companion desktop config from the source session.
  if (source.remoteDesktopCompanion === true && isRemoteDesktopProtocol(source.protocol)) {
    const companionProtocol = source.protocol;
    const mergedRdp = companionProtocol === 'rdp'
      ? sanitizeRdpConfig({
          ...(host.rdpConfig ?? {}),
          ...(source.rdpConfig ?? {}),
          ...(source.port ? { port: source.port } : {}),
        })
      : undefined;
    const mergedVnc = companionProtocol === 'vnc'
      ? sanitizeVncConfig({
          ...(host.vncConfig ?? {}),
          ...(source.vncConfig ?? {}),
          ...(source.port ? { port: source.port } : {}),
        })
      : undefined;
    const baseProtocol = isRemoteDesktopProtocol(host.protocol) ? 'ssh' : (host.protocol ?? 'ssh');
    return {
      ...host,
      protocol: baseProtocol,
      ...(mergedRdp ? { rdpConfig: mergedRdp } : {}),
      ...(mergedVnc ? { vncConfig: mergedVnc } : {}),
    };
  }

  const protocol = resolveHostProtocolFromSourceSession(source, attachExistingSession);
  const pluginConnection = isPluginHostProtocol(protocol)
    ? sanitizePluginConnection(source.pluginConnection, protocol)
      ?? sanitizePluginConnection(host.pluginConnection, protocol)
    : undefined;
  const rdpConfig = protocol === 'rdp'
    ? (sanitizeRdpConfig(source.rdpConfig) ?? sanitizeRdpConfig(host.rdpConfig))
    : undefined;
  const vncConfig = protocol === 'vnc'
    ? (sanitizeVncConfig(source.vncConfig) ?? sanitizeVncConfig(host.vncConfig))
    : undefined;
  const { pluginConnection: _pluginConnection, ...baseHost } = host;
  return {
    ...baseHost,
    hostname: source.hostname || host.hostname,
    username: source.username ?? host.username,
    port: source.port ?? (protocol === 'local' ? undefined : host.port),
    protocol,
    moshEnabled: source.moshEnabled === true,
    etEnabled: source.etEnabled === true,
    charset: source.charset ?? host.charset,
    ...(pluginConnection ? { pluginConnection } : {}),
    ...(rdpConfig ? { rdpConfig } : {}),
    ...(vncConfig ? { vncConfig } : {}),
    ...(protocol === 'serial' && source.serialConfig
      ? { serialConfig: source.serialConfig }
      : {}),
  };
}

export function resolveTerminalPopupRemoteDesktopProtocol(
  config: Pick<TerminalPopupPayload, 'sourceSession'> | null | undefined,
  host: Pick<Host, 'protocol'> | null | undefined,
): RemoteDesktopProtocol | null {
  if (isRemoteDesktopProtocol(config?.sourceSession?.protocol)) {
    return config.sourceSession.protocol;
  }
  if (isRemoteDesktopProtocol(host?.protocol)) {
    return host.protocol;
  }
  return null;
}

export function resolveTerminalPopupHost(
  config: TerminalPopupPayload,
  hosts: Host[],
  options: {
    groupConfigs?: GroupConfig[];
    proxyProfiles?: ProxyProfile[];
    localOs?: Host['os'];
    defaultLocalShell?: ResolveDefaultLocalShellContext;
  } = {},
): Host {
  const source = config.sourceSession;
  if (source.remoteDesktopCompanion === true && isRemoteDesktopProtocol(source.protocol)) {
    const vaultHost = hosts.find((candidate) => candidate.id === source.hostId);
    if (vaultHost) {
      const effectiveVaultHost = resolveEffectiveTerminalHost({
        host: vaultHost,
        groupConfigs: options.groupConfigs ?? [],
        proxyProfiles: options.proxyProfiles ?? [],
        defaultLocalShell: options.defaultLocalShell,
      });
      return applySourceSessionConnectionOverrides(
        effectiveVaultHost,
        source,
        Boolean(config.attachSessionId),
      );
    }
  }
  const resolvedHost = resolveTerminalSessionHost({
    session: source,
    hosts,
    groupConfigs: options.groupConfigs ?? [],
    proxyProfiles: options.proxyProfiles ?? [],
    localOs: options.localOs ?? 'linux',
    defaultLocalShell: options.defaultLocalShell,
  });
  return applySourceSessionConnectionOverrides(
    resolvedHost,
    source,
    Boolean(config.attachSessionId),
  );
}

export function resolveTerminalPopupReuseId(config: TerminalPopupPayload): string | undefined {
  return config.sourceSession.reuseConnectionFromSessionId;
}

function TerminalPopupPageInner({
  settings,
  allowTerminalStart = true,
}: {
  settings: SettingsState;
  /** When false (app locked), keep config listeners mounted but do not start Terminal. */
  allowTerminalStart?: boolean;
}) {
  const { t } = useI18n();
  const {
    close,
    markAttachClosePrepared,
    onPopupConfig,
    onPrepareClose,
    setWindowTitle,
  } = useTerminalPopupWindow();
  const { notifyRendererReady, onWindowCommandCloseRequested } = useWindowControls();
  const {
    isInitialized: vaultInitialized,
    hosts,
    keys,
    identities,
    proxyProfiles,
    knownHosts,
    snippets,
    snippetPackages,
    groupConfigs,
    vpnProfiles,
    customGroups,
    managedSources,
    addConnectionLog,
    updateConnectionLog,
    updateKnownHosts,
    deleteSelectedSnippets,
  } = useVaultState({ syncConnectionLogTerminalData: false });

  useEffect(() => {
    publishVaultSnapshot({
      isVaultInitialized: vaultInitialized,
      hosts,
      keys,
      identities,
      proxyProfiles,
      vpnProfiles,
      snippets,
      snippetPackages,
      customGroups,
      knownHosts,
      managedSources,
      groupConfigs,
    });
  }, [
    customGroups,
    groupConfigs,
    hosts,
    identities,
    keys,
    knownHosts,
    managedSources,
    proxyProfiles,
    snippetPackages,
    snippets,
    vaultInitialized,
    vpnProfiles,
  ]);
  const [config, setConfig] = useState<TerminalPopupPayload | null>(null);
  const [terminalReady, setTerminalReady] = useState(false);
  const [startupError, setStartupError] = useState<string | null>(null);
  const generatedSessionId = useMemo(() => crypto.randomUUID(), []);
  const attachSessionId = config?.attachSessionId;
  const attachAuthorization = config?.attachAuthorization;
  const isAttachMode = Boolean(attachSessionId);
  // Attach mode must reuse the live backend session id so input/output hit the same PTY.
  const sessionId = attachSessionId || generatedSessionId;
  const knownHostsRef = React.useRef(knownHosts);
  const attachClosePreparationRef = React.useRef<(() => Promise<void>) | null>(null);
  const closePromiseRef = React.useRef<Promise<void> | null>(null);
  const handleAttachClosePreparationChange = useCallback((prepare: (() => Promise<void>) | null) => {
    attachClosePreparationRef.current = prepare;
  }, []);
  const handleClose = useCallback(() => {
    if (closePromiseRef.current) return closePromiseRef.current;
    const closePromise = (async () => {
      if (isAttachMode && attachSessionId && attachAuthorization) {
        try {
          const preparation = attachClosePreparationRef.current?.();
          if (preparation) {
            await Promise.race([
              preparation,
              new Promise<never>((_, reject) => setTimeout(
                () => reject(new Error("Attach close preparation timed out")),
                1500,
              )),
            ]);
          }
          await markAttachClosePrepared(attachSessionId, attachAuthorization);
        } catch { /* The main-process close handshake owns the final fallback. */ }
      } else {
        captureClosingTerminalSessions([sessionId]);
      }
      await close();
    })();
    closePromiseRef.current = closePromise;
    const clearClosePromise = () => {
      if (closePromiseRef.current === closePromise) closePromiseRef.current = null;
    };
    void closePromise.then(clearClosePromise, clearClosePromise);
    return closePromise;
  }, [attachAuthorization, attachSessionId, close, isAttachMode, markAttachClosePrepared, sessionId]);
  const effectiveKnownHosts = useMemo(
    () => getEffectiveKnownHosts(knownHosts) ?? [],
    [knownHosts],
  );
  knownHostsRef.current = effectiveKnownHosts;
  const handleAddKnownHost = useCallback((knownHost: KnownHost) => {
    const nextKnownHosts = upsertKnownHost(knownHostsRef.current, knownHost);
    knownHostsRef.current = nextKnownHosts;
    updateKnownHosts(nextKnownHosts);
  }, [updateKnownHosts]);
  const popupThemeVars = useMemo(
    () => buildPopupThemeVars(settings.currentTerminalTheme),
    [settings.currentTerminalTheme],
  );

  useEffect(() => {
    const unsubscribe = onPopupConfig((payload) => {
      setConfig(payload);
      if (payload.title) {
        void setWindowTitle(payload.title);
      }
    });
    // Popup config may already be buffered by preload, so register the listener
    // before reporting renderer readiness or the buffered payload can be lost.
    notifyRendererReady();
    return unsubscribe;
  }, [notifyRendererReady, onPopupConfig, setWindowTitle]);

  useEffect(() => {
    return onWindowCommandCloseRequested(() => {
      void handleClose();
    });
  }, [handleClose, onWindowCommandCloseRequested]);

  useEffect(() => {
    return onPrepareClose((payload) => {
      if (payload.sessionId !== attachSessionId || payload.authorization !== attachAuthorization) return;
      void handleClose();
    });
  }, [attachAuthorization, attachSessionId, handleClose, onPrepareClose]);

  const defaultLocalShell = useDefaultLocalShellContext(settings.terminalSettings);

  const host = useMemo(() => {
    if (!config) return null;
    return resolveTerminalPopupHost(config, hosts, {
      groupConfigs,
      proxyProfiles,
      localOs: detectLocalOs(navigator.userAgent || navigator.platform),
      defaultLocalShell,
    });
  }, [config, groupConfigs, hosts, proxyProfiles, defaultLocalShell]);

  const chainHosts = useMemo(() => resolveTerminalChainHosts({
    host,
    hosts,
    groupConfigs,
    proxyProfiles,
  }), [groupConfigs, host, hosts, proxyProfiles]);

  const reuseId = useMemo(() => {
    if (!config) return undefined;
    return resolveTerminalPopupReuseId(config);
  }, [config]);

  const remoteDesktopProtocol = useMemo(
    () => resolveTerminalPopupRemoteDesktopProtocol(config, host),
    [config, host],
  );

  // Defer *first* backend start while app-locked so startup commands/credentials
  // do not run behind the overlay. Once a session has started, keep it mounted
  // across re-locks so the popup is not torn down mid-session (Codex P2).
  const readyToStart = Boolean(config && host && vaultInitialized && allowTerminalStart);
  const [sessionStarted, setSessionStarted] = useState(false);
  useEffect(() => {
    if (readyToStart) setSessionStarted(true);
  }, [readyToStart]);
  const ready = sessionStarted || readyToStart;
  const popupRemoteDesktopLogCreatedRef = React.useRef<string | null>(null);
  useEffect(() => {
    if (!ready || !host || !remoteDesktopProtocol) return;
    if (popupRemoteDesktopLogCreatedRef.current === sessionId) return;
    popupRemoteDesktopLogCreatedRef.current = sessionId;
    const existingLog = selectConnectionLogForTerminalDataCapture(
      [...getConnectionLogsSnapshot().connectionLogs],
      { sessionId },
    );
    if (existingLog) return;
    const spec = resolveRemoteDesktopConnectionSpec(host, remoteDesktopProtocol, identities);
    // Create the ConnectionLog synchronously before RemoteDesktopPane connects
    // so early connected/error events are never dropped, then enrich local user/host.
    addConnectionLog({
      sessionId,
      hostId: host.id,
      hostLabel: spec.isCompanion ? `${spec.label} (${remoteDesktopProtocol.toUpperCase()})` : spec.label,
      hostname: spec.hostHostname,
      username: spec.username,
      protocol: remoteDesktopProtocol,
      startTime: Date.now(),
      localUsername: 'user',
      localHostname: 'localhost',
      saved: false,
    });
    let cancelled = false;
    void getSystemUserHostInfo().then((info) => {
      if (cancelled) return;
      const log = selectConnectionLogForTerminalDataCapture(
        [...getConnectionLogsSnapshot().connectionLogs],
        { sessionId },
      );
      if (log && (info.username !== 'user' || info.hostname !== 'localhost')) {
        void updateConnectionLog(log.id, {
          localUsername: info.username,
          localHostname: info.hostname,
        });
      }
    });
    return () => {
      cancelled = true;
    };
  }, [addConnectionLog, host, identities, ready, remoteDesktopProtocol, sessionId, updateConnectionLog]);

  const handlePopupRemoteDesktopCloseCapture = useCallback(
    async (closingSessionId: string) => {
      const { connectionLogs } = getConnectionLogsSnapshot();
      const matchingLog = selectConnectionLogForTerminalDataCapture([...connectionLogs], {
        sessionId: closingSessionId,
      });
      if (matchingLog) {
        await updateConnectionLog(matchingLog.id, { endTime: Date.now() });
      }
    },
    [updateConnectionLog],
  );

  const startupRevealDelayMs = useMemo(() => {
    // Attach mode shows the live session immediately (no startup command).
    if (isAttachMode) return 0;
    if (!config?.startupCommand) return 0;
    const configuredDelay = settings.terminalSettings?.startupCommandDelayMs;
    const startupDelay = typeof configuredDelay === 'number' && Number.isFinite(configuredDelay)
      ? Math.max(0, configuredDelay)
      : 600;
    return Math.min(
      POPUP_STARTUP_REVEAL_MAX_DELAY_MS,
      Math.max(POPUP_STARTUP_REVEAL_MIN_DELAY_MS, startupDelay + POPUP_STARTUP_REVEAL_EXTRA_DELAY_MS),
    );
  }, [config?.startupCommand, isAttachMode, settings.terminalSettings?.startupCommandDelayMs]);
  const revealTerminal = useCallback(() => {
    setTerminalReady(true);
  }, []);

  useEffect(() => {
    setTerminalReady(false);
    setStartupError(null);
  }, [config?.popupId, sessionId]);

  useEffect(() => {
    if (!ready) return undefined;
    if (isAttachMode) {
      setTerminalReady(true);
      return undefined;
    }
    const timeout = window.setTimeout(() => setTerminalReady(true), startupRevealDelayMs);
    return () => window.clearTimeout(timeout);
  }, [config?.popupId, isAttachMode, ready, startupRevealDelayMs]);

  return (
    <div
      className="h-screen flex flex-col overflow-hidden bg-[color:var(--terminal-popup-bg)] text-[color:var(--terminal-popup-fg)]"
      data-section="terminal-popup"
      style={popupThemeVars}
    >
      <div
        className="app-drag relative shrink-0 h-9 flex items-center bg-[color:var(--terminal-popup-bg)]"
        data-section="terminal-popup-titlebar"
      >
        {isMac && <div className="h-9 w-[92px] shrink-0" />}
        <TerminalPopupTitleIcon icon={config?.icon} />
        <div className={cn(
          'min-w-0 flex-1 pr-3 text-left text-[12px] font-medium text-[color:var(--terminal-popup-fg)] opacity-70',
          config?.icon ? 'pl-1.5' : 'pl-3',
          !isMac && 'pl-4 text-left',
        )}>
          <div className="max-w-full truncate">
            {config?.title ?? ''}
          </div>
        </div>
        {!isMac && <TerminalPopupWindowControls mac={false} onClose={() => void handleClose()} />}
      </div>
      {!ready || !config || !host ? (
        <TerminalPopupSpinner />
      ) : startupError ? (
        <TerminalPopupStartupError
          message={startupError}
          closeLabel={t('common.close')}
          onClose={() => void handleClose()}
        />
      ) : remoteDesktopProtocol ? (
        <div className="relative flex-1 min-h-0 flex flex-col bg-black">
          <Suspense fallback={<TerminalPopupBlank />}>
            <LazyRemoteDesktopPane
              sessionId={sessionId}
              protocol={remoteDesktopProtocol}
              host={host}
              chainHosts={chainHosts}
              keys={keys}
              identities={identities}
              knownHosts={effectiveKnownHosts}
              isVisible
              isFocused
              onTerminalDataCapture={handlePopupRemoteDesktopCloseCapture}
              onCloseSession={() => {
                void handleClose();
              }}
            />
          </Suspense>
        </div>
      ) : (
        <div className="relative flex-1 min-h-0 flex flex-col bg-[color:var(--terminal-popup-bg)]">
          <Suspense fallback={<TerminalPopupBlank />}>
            <Terminal
              host={host}
              keys={keys}
              identities={identities}
              snippets={snippets}
              snippetPackages={snippetPackages}
              chainHosts={chainHosts}
              compactToolbar
              onDeleteSnippets={deleteSelectedSnippets}
              lineTimestampsAvailable={false}
              knownHosts={effectiveKnownHosts}
              onAddKnownHost={handleAddKnownHost}
              isVisible
              isFocused
              fontFamilyId={settings.terminalFontFamilyId}
              fontSize={settings.terminalFontSize}
              terminalTheme={settings.currentTerminalTheme}
              followAppTerminalTheme={settings.followAppTerminalTheme}
              accentMode={settings.accentMode}
              customAccent={settings.customAccent}
              terminalSettings={settings.terminalSettings}
              sshDebugLogEnabled={settings.sshDebugLogsEnabled}
              shellType={config.sourceSession.shellType}
              vaultInitializedOverride={vaultInitialized}
              disableTerminalFontZoom={settings.disableTerminalFontZoom}
              sessionId={sessionId}
              startupCommand={isAttachMode ? undefined : config.startupCommand}
              reuseConnectionFromSessionId={isAttachMode ? undefined : reuseId}
              attachExistingSession={isAttachMode}
              attachAuthorization={attachAuthorization}
              onAttachClosePreparationChange={handleAttachClosePreparationChange}
              serialConfig={isAttachMode ? config.sourceSession.serialConfig : undefined}
              onCloseSession={() => {
                void handleClose();
              }}
              onSessionExit={(_closedSessionId, evt) => {
                if (shouldCloseTerminalPopupOnExit(evt, {
                  autoCloseOnExit: settings.terminalSettings.autoCloseOnExit,
                  isAttachMode,
                })) {
                  void handleClose();
                  return;
                }
                if (shouldRevealTerminalPopupOnExit(evt, {
                  autoCloseOnExit: settings.terminalSettings.autoCloseOnExit,
                  isAttachMode,
                })) {
                  revealTerminal();
                  return;
                }
                if (!terminalReady && config.startupCommand && !isAttachMode) {
                  setStartupError(t('systemManager.popup.startupFailed'));
                }
              }}
              onStatusChange={(_changedSessionId, status) => {
                if (isAttachMode && status === 'connected') revealTerminal();
                if (!config.startupCommand && status === 'connected') revealTerminal();
              }}
              onTerminalDataCapture={revealTerminal}
            />
          </Suspense>
          {!terminalReady && (
            <div className="pointer-events-none absolute inset-0 z-10">
              <TerminalPopupSpinner />
            </div>
          )}
        </div>
      )}
    </div>
  );
}

export default function TerminalPopupPage({
  settings,
  allowTerminalStart = true,
}: {
  settings: SettingsState;
  allowTerminalStart?: boolean;
}) {
  useEffect(() => setupVaultAgentBridge(), []);

  return (
    <I18nProvider locale={settings.uiLanguage}>
      <TerminalPopupPageInner
        settings={settings}
        allowTerminalStart={allowTerminalStart}
      />
      <PluginAuthenticationHost />
      <MultilinePasteConfirmHost />
    </I18nProvider>
  );
}
