import test from 'node:test';
import assert from 'node:assert/strict';
import React, { useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { JSDOM } from 'jsdom';

import { activeTabStore } from '../../application/state/activeTabStore.ts';
import {
  EMPTY_VAULT_SNAPSHOT,
  publishVaultSnapshot,
  useVaultSnapshotField,
} from '../../application/state/vaultSnapshotStore.ts';
import { resolveTerminalVaultInitialized } from '../terminal/restoredSessionGate.ts';
import { TERMINAL_THEMES } from '../../infrastructure/config/terminalThemes.ts';
import type { Host, Identity, KnownHost, SSHKey, TerminalSession } from '../../domain/models.ts';

function installDomEnvironment() {
  const dom = new JSDOM('<!doctype html><html><body><div id="root"></div></body></html>', {
    url: 'http://localhost/',
  });
  const storageBacking = new Map<string, string>();
  const storage = {
    getItem: (key: string) => storageBacking.get(key) ?? null,
    setItem: (key: string, value: string) => {
      storageBacking.set(key, value);
    },
    removeItem: (key: string) => {
      storageBacking.delete(key);
    },
    clear: () => {
      storageBacking.clear();
    },
  };

  const prev = {
    window: globalThis.window,
    document: globalThis.document,
    navigator: Object.getOwnPropertyDescriptor(globalThis, 'navigator'),
    localStorage: Object.getOwnPropertyDescriptor(globalThis, 'localStorage'),
    ResizeObserver: globalThis.ResizeObserver,
    HTMLElement: globalThis.HTMLElement,
    Node: globalThis.Node,
    Element: globalThis.Element,
    getComputedStyle: globalThis.getComputedStyle,
    requestAnimationFrame: globalThis.requestAnimationFrame,
    cancelAnimationFrame: globalThis.cancelAnimationFrame,
    IS_REACT_ACT_ENVIRONMENT: (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT,
  };

  class StubResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  (globalThis as Record<string, unknown>).window = dom.window;
  (globalThis as Record<string, unknown>).document = dom.window.document;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: dom.window.navigator,
  });
  Object.defineProperty(globalThis, 'localStorage', {
    configurable: true,
    value: storage,
  });
  Object.defineProperty(dom.window, 'localStorage', {
    configurable: true,
    value: storage,
  });
  (globalThis as Record<string, unknown>).ResizeObserver = StubResizeObserver;
  (dom.window as unknown as Record<string, unknown>).ResizeObserver = StubResizeObserver;
  (globalThis as Record<string, unknown>).HTMLElement = dom.window.HTMLElement;
  (globalThis as Record<string, unknown>).Node = dom.window.Node;
  (globalThis as Record<string, unknown>).Element = dom.window.Element;
  (globalThis as Record<string, unknown>).getComputedStyle = dom.window.getComputedStyle.bind(dom.window);
  (globalThis as Record<string, unknown>).requestAnimationFrame = (cb: FrameRequestCallback) => setTimeout(() => cb(Date.now()), 0) as unknown as number;
  (globalThis as Record<string, unknown>).cancelAnimationFrame = (id: number) => clearTimeout(id);
  (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

  return {
    dom,
    restore: () => {
      (globalThis as Record<string, unknown>).window = prev.window;
      (globalThis as Record<string, unknown>).document = prev.document;
      if (prev.navigator) Object.defineProperty(globalThis, 'navigator', prev.navigator);
      if (prev.localStorage) Object.defineProperty(globalThis, 'localStorage', prev.localStorage);
      (globalThis as Record<string, unknown>).ResizeObserver = prev.ResizeObserver;
      (globalThis as Record<string, unknown>).HTMLElement = prev.HTMLElement;
      (globalThis as Record<string, unknown>).Node = prev.Node;
      (globalThis as Record<string, unknown>).Element = prev.Element;
      (globalThis as Record<string, unknown>).getComputedStyle = prev.getComputedStyle;
      (globalThis as Record<string, unknown>).requestAnimationFrame = prev.requestAnimationFrame;
      (globalThis as Record<string, unknown>).cancelAnimationFrame = prev.cancelAnimationFrame;
      (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = prev.IS_REACT_ACT_ENVIRONMENT;
    },
  };
}

test('TerminalLayerTabBridge forwards isVaultInitialized and updates keys/identities when sessionHostsMap stays unchanged (#4428)', async () => {
  const env = installDomEnvironment();
  const { TerminalLayerTabBridge } = await import('./TerminalLayerTabBridge.tsx');

  const session: TerminalSession = {
    id: 'session-1',
    hostId: 'host-1',
    hostLabel: 'TEST-myhost-TEST',
    hostname: '10.243.2.231',
    username: 'produser',
    status: 'connecting',
    protocol: 'ssh',
  };
  const fallbackHost: Host = {
    id: 'host-1',
    label: 'TEST-myhost-TEST',
    hostname: '10.243.2.231',
    port: 22,
    username: 'produser',
    os: 'linux',
    tags: [],
    createdAt: 0,
  };
  const hydratedHost: Host = {
    ...fallbackHost,
    authMethod: 'key',
    identityFileId: 'key-1',
  };
  const importedKey: SSHKey = {
    id: 'key-1',
    label: 'Imported Key',
    type: 'ED25519',
    privateKey: '-----BEGIN OPENSSH PRIVATE KEY-----\ntest\n-----END OPENSSH PRIVATE KEY-----',
    publicKey: 'ssh-ed25519 AAAA test',
    passphrase: 'secret',
    source: 'imported',
    category: 'key',
    created: 0,
  };
  const identity: Identity = {
    id: 'id-1',
    label: 'Prod Identity',
    username: 'produser',
    authMethod: 'key',
    keyId: 'key-1',
    created: 0,
  };
  const knownHost: KnownHost = {
    id: 'kh-1',
    hostname: '10.243.2.231',
    port: 22,
    keyType: 'ssh-ed25519',
    publicKey: 'AAAAC3NzaC1lZDI1NTE5AAAAtest',
    fingerprint: 'SHA256:test',
    discoveredAt: 0,
  };

  const noop = () => {};
  const terminalTheme = TERMINAL_THEMES[0];

  const observedPanesProps: Array<{
    isVaultInitialized: boolean | undefined;
    keyCount: number;
    identityCount: number;
    knownHostCount: number;
  }> = [];
  const bootedTerminals: Array<{
    keyCount: number;
    identityCount: number;
    hasPrivateKey: boolean;
  }> = [];

  function SpyTerminalPanesHost(props: {
    isVaultInitialized?: boolean;
    keys: SSHKey[];
    identities: Identity[];
    knownHosts: KnownHost[];
  }) {
    observedPanesProps.push({
      isVaultInitialized: props.isVaultInitialized,
      keyCount: props.keys.length,
      identityCount: props.identities.length,
      knownHostCount: props.knownHosts.length,
    });

    const sharedVaultInitialized = useVaultSnapshotField('isVaultInitialized');
    const vaultInitialized = resolveTerminalVaultInitialized(
      sharedVaultInitialized,
      props.isVaultInitialized,
    );

    useEffect(() => {
      if (!vaultInitialized) return;
      bootedTerminals.push({
        keyCount: props.keys.length,
        identityCount: props.identities.length,
        hasPrivateKey: Boolean(props.keys[0]?.privateKey),
      });
      // Mirror useTerminalEffects boot effect gating on vaultInitialized.
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [vaultInitialized]);

    return null;
  }

  const sessions = [session];
  const workspaces: [] = [];
  const workspaceById = new Map();
  const sftpHostForTab = new Map();
  const sftpHostSourceSessionForTab = new Map();
  const sftpAuthHostBySessionId = new Map();
  const sidePanelOpenTabs = new Map();
  const sidePanelLayouts = new Map();
  const magnifiedPanesByTab = new Map();
  const emptyArray: string[] = [];
  const emptySet = new Set<string>();
  const emptyMap = new Map();
  const terminalSettings = {};

  const makeStableBag = (overrides: {
    hosts: Host[];
    sessionHostsMap: Map<string, Host>;
    keys: SSHKey[];
    identities: Identity[];
    knownHosts: KnownHost[];
    isVaultInitialized: boolean;
  }): Record<string, unknown> => ({
    accentMode: 'theme',
    activeTabIdRef: { current: session.id },
    activeWorkspaceRef: { current: undefined },
    activeSessionRef: { current: session },
    focusedSessionIdRef: { current: undefined },
    activityTrackedSessions: sessions,
    AIChatPanelsHost: () => null,
    AISidePanelStateRoot: () => null,
    Array,
    Button: () => null,
    ChunkedEscapeFilter: class {},
    FolderTree: () => null,
    History: () => null,
    HistorySidePanel: () => null,
    MessageSquare: () => null,
    NotesManager: () => null,
    Palette: () => null,
    PanelLeft: () => null,
    PanelRight: () => null,
    ScriptsSidePanel: () => null,
    SftpSidePanel: () => null,
    TerminalComposeBar: () => null,
    TerminalPanesHost: SpyTerminalPanesHost,
    ThemeSidePanel: () => null,
    Tooltip: ({ children }: { children?: React.ReactNode }) => children ?? null,
    TooltipContent: () => null,
    TooltipTrigger: ({ children }: { children?: React.ReactNode }) => children ?? null,
    X: () => null,
    Zap: () => null,
    clearThemeIntent: noop,
    customAccent: '',
    customGroups: [],
    disableTerminalFontZoom: false,
    draggingSessionId: null,
    editorWordWrap: false,
    effectiveHosts: overrides.hosts,
    filterTabsMap: emptyMap,
    followAppTerminalTheme: false,
    fontSize: 14,
    getActiveTerminalSessionId: () => session.id,
    getSessionActivityIdsToClear: () => [],
    getTerminalCwd: () => null,
    handleAddKnownHost: noop,
    handleAddSelectionToAI: noop,
    handleBackFromNotes: noop,
    handleBroadcastInput: noop,
    handleBroadcastInterruptPriorityChange: noop,
    handleCloseSession: noop,
    handleCloseSidePanel: noop,
    handleCloseSidePanelPane: noop,
    handleCommandExecuted: noop,
    handleCommandSubmitted: noop,
    handleComposeSend: noop,
    handleEndSessionDrag: noop,
    handleFocusAIScopeTarget: noop,
    handleFocusSidePanelPane: noop,
    handleHistoryClear: noop,
    handleHistoryDelete: noop,
    handleHistoryPaste: noop,
    handleHistoryRun: noop,
    handleMagnifySidePanelPane: noop,
    handleMagnifyTerminalPane: noop,
    handleOpenAI: noop,
    handleOpenBrowser: noop,
    handleOpenHistory: noop,
    handleOpenHostFromNotes: noop,
    handleOpenNotes: noop,
    handleOpenScripts: noop,
    handleOpenSftp: noop,
    handleOpenSystem: noop,
    handleOpenTheme: noop,
    handleOsDetected: noop,
    handlePauseScriptRun: noop,
    handlePendingTerminalSelectionConsumed: noop,
    handlePendingUploadHandled: noop,
    handleProgrammaticCommandLogRewriteChange: noop,
    handleResizeSidePanelSplit: noop,
    handleRestoreMagnifiedPane: noop,
    handleResumeScriptRun: noop,
    handleRunScriptFromPanel: noop,
    handleRunScriptOnWorkspace: noop,
    handleSessionExit: noop,
    handleSftpActiveExternalEditsChange: noop,
    handleSftpActiveTransfersChange: noop,
    handleSftpCurrentPathChange: noop,
    handleSftpInitialLocationApplied: noop,
    handleSnippetClickForFocusedSession: noop,
    handleSnippetExecutorChange: noop,
    handleSnippetFromPanel: noop,
    handleSplitSidePanelPane: noop,
    handleStartRecordingFromPanel: noop,
    handleStatusChange: noop,
    handleStopScriptRun: noop,
    handleSwitchSidePanelTab: noop,
    handleTerminalBell: noop,
    handleTerminalCwdChange: noop,
    handleTerminalDataCapture: noop,
    handleTerminalFontSizeChange: noop,
    handleTerminalOutput: noop,
    handleTerminalPaneInteraction: noop,
    handleTerminalTitleChange: noop,
    handleToggleAiFromTopBar: noop,
    handleToggleScriptsSidePanel: noop,
    handleToggleSftpFromBar: noop,
    handleToggleSidePanel: noop,
    handleToggleWorkspaceComposeBar: noop,
    handleUpdateHost: noop,
    handleWithdrawPluginSidebarPane: noop,
    hasNotifiableTerminalOutput: () => false,
    hostMap: new Map(overrides.hosts.map((h) => [h.id, h])),
    hosts: overrides.hosts,
    hostsRef: { current: overrides.hosts },
    hotkeyScheme: 'disabled',
    identities: overrides.identities,
    isBroadcastEnabled: () => false,
    isComposeBarOpen: false,
    isComposeSendToAll: () => false,
    isGlobalBroadcastEnabled: false,
    isGlobalComposeSendToAll: false,
    isVaultInitialized: overrides.isVaultInitialized,
    keyBindings: [],
    keys: overrides.keys,
    knownHosts: overrides.knownHosts,
    lastSidePanelTabRef: { current: null },
    magnifiedPanesByTab,
    mountedAiTabIds: emptyArray,
    mountedSftpTabIds: emptyArray,
    notesMountedTabIds: emptyArray,
    browserMountedTabIds: emptyArray,
    notesOpenNoteByTab: emptyMap,
    onAddSessionToWorkspace: noop,
    onAppendHostToWorkspace: noop,
    onClearSessionFontSizeOverride: noop,
    onConnectRemoteDesktop: noop,
    onConnectToHost: noop,
    onCopySession: noop,
    onCopySessionToNewWindow: noop,
    onCreateLocalTerminal: noop,
    onCreateWorkspaceFromSessions: noop,
    onDuplicateSession: noop,
    onHotkeyAction: noop,
    onMoveWorkspacePane: noop,
    onOpenVaultHostFromChat: noop,
    onOpenVaultNoteFromChat: noop,
    onOpenVaultSectionFromChat: noop,
    onOpenVaultSnippetFromChat: noop,
    onRemoveSessionFromWorkspace: noop,
    onReorderTabs: noop,
    onReorderWorkspaceSessions: noop,
    onRequestAddToWorkspace: noop,
    onSaveWorkspaceLayoutAsDefault: noop,
    onSessionData: () => noop,
    onSetDraggingSessionId: noop,
    onSetWorkspaceAnchorChat: noop,
    onSetWorkspaceFocusedSession: noop,
    onSplitSession: noop,
    onSplitSessionRef: { current: noop },
    onStartSessionDrag: noop,
    onStartSessionRename: noop,
    onSubmitSessionRename: noop,
    onToggleBroadcastRef: { current: noop },
    onToggleComposeSendTarget: noop,
    onToggleGlobalBroadcastRef: { current: noop },
    onToggleGlobalComposeSendTarget: noop,
    onToggleWorkspaceViewMode: noop,
    onToggleWorkspaceViewModeRef: { current: noop },
    onUpdateHost: noop,
    onUpdateSessionCodingCliProvider: noop,
    onUpdateSessionDynamicTitle: noop,
    onUpdateSessionFontSize: noop,
    onUpdateSessionRestoreCwd: noop,
    onUpdateSplitSizes: noop,
    onUpdateTerminalFontFamilyId: noop,
    onUpdateTerminalFontSize: noop,
    onUpdateTerminalFontWeight: noop,
    onUpdateTerminalThemeId: noop,
    pendingTerminalSelectionForAI: null,
    persistSidePanelHeight: noop,
    persistSidePanelWidth: noop,
    pickTerminalTheme: noop,
    portForwardingRules: [],
    portForwardingRulesRef: { current: [] },
    refocusActiveTerminalSession: noop,
    refocusTerminalSession: noop,
    resolvedSessionHostIds: new Set(overrides.hosts.length > 0 ? [session.id] : []),
    resolveSessionAppearance: () => ({
      theme: terminalTheme,
      fontFamilyId: 'default',
      fontSize: 14,
      fontWeight: 400,
    }),
    restoreTerminalCwd: false,
    scriptsMountedTabIds: emptyArray,
    sessionActivityStore: {
      markActivity: noop,
      clearActivity: noop,
      prune: noop,
    },
    sessionChainHostsMap: emptyMap,
    sessionHostsMap: overrides.sessionHostsMap,
    sessionLogConfig: undefined,
    sessionSudoAutofillCandidatesMap: emptyMap,
    sessionSudoAutofillPasswordsMap: emptyMap,
    sessions,
    sessionsRef: { current: sessions },
    setEditorWordWrap: noop,
    setIsComposeBarOpen: noop,
    setPendingTerminalSelectionForAI: noop,
    setSftpFollowTerminalCwd: noop,
    setSftpHostForTab: noop,
    setSftpHostSourceSessionForTab: noop,
    setSftpInitialLocationForTab: noop,
    setSftpPendingUploadsForTab: noop,
    setSidePanelHeight: noop,
    setSidePanelLayouts: noop,
    setSidePanelOpenTabs: noop,
    setSidePanelPosition: noop,
    setSidePanelWidth: noop,
    settleManualThemeIntent: noop,
    sftpAuthHostBySessionId,
    sftpAutoSync: false,
    sftpDefaultViewMode: 'list',
    sftpDoubleClickBehavior: 'open',
    sftpFollowTerminalCwd: false,
    sftpHostForTab,
    sftpHostSourceSessionForTab,
    sftpInitialLocationForTab: emptyMap,
    sftpPaneClosedTabIdsRef: { current: new Set() },
    sftpPendingUploadsForTab: emptyMap,
    sftpRetainedAfterCloseTabIdsRef: { current: new Set() },
    sftpShowHiddenFiles: false,
    sftpUseCompressedUpload: false,
    shouldMarkSessionActivity: () => false,
    showHostTreeSidebar: false,
    sidePanelHeight: 240,
    sidePanelLayouts,
    sidePanelOpenTabs,
    sidePanelPosition: 'right',
    sidePanelWidth: 320,
    snippetPackages: [],
    snippets: [],
    splitHorizontalHandlersRef: { current: new Map() },
    splitVerticalHandlersRef: { current: new Map() },
    sshDebugLogsEnabled: false,
    systemMountedTabIds: emptyArray,
    t: (key: string) => key,
    terminalFontFamilyId: 'default',
    terminalRendererCwdBySessionRef: { current: new Map() },
    terminalRendererCwdSourceBySessionRef: { current: new Map() },
    terminalSettings,
    terminalTheme,
    terminalThemeId: 'dark',
    themeMountedTabIds: emptyArray,
    toggleScriptsSidePanelRef: { current: noop },
    toggleSidePanelRef: { current: noop },
    updateHosts: noop,
    updateSnippetPackages: noop,
    updateSnippets: noop,
    validAIScopeTargetIds: emptySet,
    validSessionActivityIds: emptySet,
    workspaceBroadcastHandlersRef: { current: new Map() },
    workspaceById,
    workspaceFocusHandlersRef: { current: new Map() },
    workspaces,
    workspacesRef: { current: workspaces },
    canUseGlobalBroadcast: false,
    setAiMountedTabIds: noop,
    setNotesMountedTabIds: noop,
    setNotesOpenNoteByTab: noop,
    setScriptsMountedTabIds: noop,
    setSystemMountedTabIds: noop,
    setThemeMountedTabIds: noop,
  });

  publishVaultSnapshot(EMPTY_VAULT_SNAPSHOT);
  activeTabStore.setActiveTabId(session.id);

  const fallbackHostsMap = new Map([[session.id, fallbackHost]]);
  const hydratedHostsMap = new Map([[session.id, hydratedHost]]);
  const stableRef = {
    current: makeStableBag({
      hosts: [],
      sessionHostsMap: fallbackHostsMap,
      keys: [],
      identities: [],
      knownHosts: [],
      isVaultInitialized: false,
    }),
  };

  const root = createRoot(env.dom.window.document.getElementById('root')!);
  try {
    // 1. Initial mount before vault hydration.
    await React.act(async () => {
      root.render(React.createElement(TerminalLayerTabBridge, { stableRef }));
    });
    assert.deepEqual(observedPanesProps.at(-1), {
      isVaultInitialized: false,
      keyCount: 0,
      identityCount: 0,
      knownHostCount: 0,
    });
    assert.equal(bootedTerminals.length, 0);

    // 2. Hosts finish decrypting first (sessionHostsMap changes while keys are still empty).
    stableRef.current = makeStableBag({
      hosts: [hydratedHost],
      sessionHostsMap: hydratedHostsMap,
      keys: [],
      identities: [],
      knownHosts: [],
      isVaultInitialized: false,
    });
    await React.act(async () => {
      root.render(React.createElement(TerminalLayerTabBridge, { stableRef }));
    });
    assert.deepEqual(observedPanesProps.at(-1), {
      isVaultInitialized: false,
      keyCount: 0,
      identityCount: 0,
      knownHostCount: 0,
    });
    assert.equal(bootedTerminals.length, 0);

    // 3. Keys, identities, and knownHosts finish decrypting while sessionHostsMap and sessions stay unchanged.
    stableRef.current = makeStableBag({
      hosts: [hydratedHost],
      sessionHostsMap: hydratedHostsMap,
      keys: [importedKey],
      identities: [identity],
      knownHosts: [knownHost],
      isVaultInitialized: false,
    });
    await React.act(async () => {
      root.render(React.createElement(TerminalLayerTabBridge, { stableRef }));
    });
    assert.deepEqual(observedPanesProps.at(-1), {
      isVaultInitialized: false,
      keyCount: 1,
      identityCount: 1,
      knownHostCount: 1,
    });
    assert.equal(bootedTerminals.length, 0);

    // 4. Shared vault snapshot flips initialized before TerminalLayer props commit:
    //    forwarded isVaultInitialized=false must keep the terminal gated.
    await React.act(async () => {
      publishVaultSnapshot({
        ...EMPTY_VAULT_SNAPSHOT,
        isVaultInitialized: true,
        hosts: [hydratedHost],
        keys: [importedKey],
        identities: [identity],
        knownHosts: [knownHost],
      });
    });
    assert.equal(bootedTerminals.length, 0);

    // 5. TerminalLayer commits isVaultInitialized=true alongside hydrated keys/identities.
    stableRef.current = makeStableBag({
      hosts: [hydratedHost],
      sessionHostsMap: hydratedHostsMap,
      keys: [importedKey],
      identities: [identity],
      knownHosts: [knownHost],
      isVaultInitialized: true,
    });
    await React.act(async () => {
      root.render(React.createElement(TerminalLayerTabBridge, { stableRef }));
    });
    assert.deepEqual(observedPanesProps.at(-1), {
      isVaultInitialized: true,
      keyCount: 1,
      identityCount: 1,
      knownHostCount: 1,
    });
    assert.deepEqual(bootedTerminals, [
      {
        keyCount: 1,
        identityCount: 1,
        hasPrivateKey: true,
      },
    ]);
  } finally {
    await React.act(async () => {
      root.unmount();
    });
    publishVaultSnapshot(EMPTY_VAULT_SNAPSHOT);
    activeTabStore.setActiveTabId('vault');
    env.restore();
  }
});
