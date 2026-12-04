import { useLayoutEffect, useMemo } from 'react';

import {
  AppSessionRuntimeContext,
  registerAppSessionRuntime,
} from '../../state/appRuntimeBridge';
import {
  publishSessionSnapshot,
  registerSessionSnapshotActions,
} from '../../state/sessionSnapshotStore';
import { useSessionState } from '../../state/useSessionState';
import type { ReactNode } from 'react';

export type SessionPublisherProps = {
  /** Peer session windows must not write the main window's restore record. */
  persistSessionRestore: boolean;
  children?: ReactNode;
};

/**
 * Owns `useSessionState` and publishes it the same three ways `VaultPublisher`
 * publishes the vault: catalog into `sessionSnapshotStore`, mutators into its
 * action slot, and the whole runtime onto `appRuntimeBridge` for App.
 */
export function SessionPublisher({ persistSessionRestore, children }: SessionPublisherProps) {
  const session = useSessionState({ persistSessionRestore });
  const {
    sessions,
    orphanSessions,
    workspaces,
    logViews,
    draggingSessionId,
    sessionRenameTarget,
    workspaceRenameTarget,
    setActiveTabId,
    closeSession,
    closeSessions,
    closeWorkspace,
    openLogView,
    closeLogView,
    setDraggingSessionId,
    startSessionRename,
    renameSessionInline,
    submitSessionRename,
    resetSessionRename,
    startWorkspaceRename,
    submitWorkspaceRename,
    resetWorkspaceRename,
    removeSessionFromWorkspace,
    setWorkspaceFocusedSession,
    setWorkspaceAnchorChat,
    toggleWorkspaceViewMode,
    createLocalTerminal,
    createSerialSession,
    connectToHost,
    connectToHostRemoteDesktop,
    updateSessionStatus,
    updateSessionFontSize,
    clearSessionFontSizeOverride,
    createWorkspaceWithHosts,
    createWorkspaceFromSessions,
    convertSessionToWorkspace,
    addSessionToWorkspace,
    moveWorkspacePane,
    appendHostToWorkspace,
    appendHostToWorkspaceConfirmed,
    appendLocalTerminalToWorkspace,
    createWorkspaceFromTargets,
    updateSplitSizes,
    splitSession,
    reorderWorkspaceSessions,
    moveFocusInWorkspace,
    runSnippet,
    getOrderedWorkTabs,
    reorderTabs,
    toggleBroadcast,
    isBroadcastEnabled,
    toggleComposeSendTarget,
    isComposeSendToAll,
    toggleGlobalBroadcast,
    isGlobalBroadcastEnabled,
    toggleGlobalComposeSendTarget,
    isGlobalComposeSendToAll,
    canUseGlobalBroadcast,
    copySession,
    copyWorkspace,
    createSessionFromCloneSource,
    updateSessionRestoreCwd,
    getSessionRestoreCwd,
    updateSessionDynamicTitle,
    updateSessionPromptHost,
    updateSessionCodingCliProvider,
  } = session;

  useLayoutEffect(() => {
    registerAppSessionRuntime(session);
  }, [session]);

  // Only a real unmount clears the slot; see VaultPublisher for why.
  useLayoutEffect(() => () => {
    registerAppSessionRuntime(null);
  }, []);

  useLayoutEffect(() => {
    publishSessionSnapshot({
      sessions,
      orphanSessions,
      workspaces,
      logViews,
      draggingSessionId,
      sessionRenameTarget,
      workspaceRenameTarget,
    });
  }, [
    draggingSessionId,
    logViews,
    orphanSessions,
    sessionRenameTarget,
    sessions,
    workspaceRenameTarget,
    workspaces,
  ]);

  const sessionActions = useMemo(() => ({
    setActiveTabId,
    closeSession,
    closeSessions,
    closeWorkspace,
    openLogView,
    closeLogView,
    setDraggingSessionId,
    startSessionRename,
    renameSessionInline,
    submitSessionRename,
    resetSessionRename,
    startWorkspaceRename,
    submitWorkspaceRename,
    resetWorkspaceRename,
    removeSessionFromWorkspace,
    setWorkspaceFocusedSession,
    setWorkspaceAnchorChat,
    toggleWorkspaceViewMode,
    createLocalTerminal,
    createSerialSession,
    connectToHost,
    connectToHostRemoteDesktop,
    updateSessionStatus,
    updateSessionFontSize,
    clearSessionFontSizeOverride,
    createWorkspaceWithHosts,
    createWorkspaceFromSessions,
    convertSessionToWorkspace,
    addSessionToWorkspace,
    moveWorkspacePane,
    appendHostToWorkspace,
    appendHostToWorkspaceConfirmed,
    appendLocalTerminalToWorkspace,
    createWorkspaceFromTargets,
    updateSplitSizes,
    splitSession,
    reorderWorkspaceSessions,
    moveFocusInWorkspace,
    runSnippet,
    getOrderedWorkTabs,
    reorderTabs,
    toggleBroadcast,
    isBroadcastEnabled,
    toggleComposeSendTarget,
    isComposeSendToAll,
    toggleGlobalBroadcast,
    isGlobalBroadcastEnabled,
    toggleGlobalComposeSendTarget,
    isGlobalComposeSendToAll,
    canUseGlobalBroadcast,
    copySession,
    copyWorkspace,
    createSessionFromCloneSource,
    updateSessionRestoreCwd,
    getSessionRestoreCwd,
    updateSessionDynamicTitle,
    updateSessionPromptHost,
    updateSessionCodingCliProvider,
  }), [
    addSessionToWorkspace,
    moveWorkspacePane,
    appendHostToWorkspace,
    appendHostToWorkspaceConfirmed,
    appendLocalTerminalToWorkspace,
    clearSessionFontSizeOverride,
    closeLogView,
    closeSession,
    closeSessions,
    closeWorkspace,
    connectToHost,
    connectToHostRemoteDesktop,
    copySession,
    copyWorkspace,
    createLocalTerminal,
    createSerialSession,
    createSessionFromCloneSource,
    createWorkspaceFromSessions,
    convertSessionToWorkspace,
    createWorkspaceFromTargets,
    createWorkspaceWithHosts,
    getOrderedWorkTabs,
    getSessionRestoreCwd,
    isBroadcastEnabled,
    isComposeSendToAll,
    isGlobalBroadcastEnabled,
    isGlobalComposeSendToAll,
    moveFocusInWorkspace,
    openLogView,
    canUseGlobalBroadcast,
    removeSessionFromWorkspace,
    renameSessionInline,
    reorderTabs,
    reorderWorkspaceSessions,
    resetSessionRename,
    resetWorkspaceRename,
    runSnippet,
    setActiveTabId,
    setDraggingSessionId,
    setWorkspaceFocusedSession,
    setWorkspaceAnchorChat,
    splitSession,
    startSessionRename,
    startWorkspaceRename,
    submitSessionRename,
    submitWorkspaceRename,
    toggleBroadcast,
    toggleComposeSendTarget,
    toggleGlobalBroadcast,
    toggleGlobalComposeSendTarget,
    toggleWorkspaceViewMode,
    updateSessionCodingCliProvider,
    updateSessionDynamicTitle,
    updateSessionPromptHost,
    updateSessionFontSize,
    updateSessionRestoreCwd,
    updateSessionStatus,
    updateSplitSizes,
  ]);

  useLayoutEffect(() => {
    registerSessionSnapshotActions(sessionActions);
    return () => {
      registerSessionSnapshotActions(null);
    };
  }, [sessionActions]);

  return (
    <AppSessionRuntimeContext.Provider value={session}>
      {children}
    </AppSessionRuntimeContext.Provider>
  );
}
