import "@fontsource/mona-sans/400.css";
import "@fontsource/mona-sans/500.css";
import "@fontsource/mona-sans/600.css";
import "@fontsource/mona-sans/700.css";
import React, { useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider, useI18n } from "@/application/i18n/I18nProvider";
import { copyWorkspaceWithCurrentShellImpl, handleEscapeKeyDownImpl, handleGlobalHotkeyKeyDownImpl, executeHotkeyActionImpl } from "@/application/app/AppHandlers";
import { DEFAULT_KEY_BINDINGS, matchesKeyBinding } from "@/domain/models/keyBindings";
import { QuickSwitcherOverlay } from "@/application/app/QuickSwitcherOverlay";
import { useActiveTabId } from "@/application/state/activeTabStore";
import { useSessionState } from "@/application/state/useSessionState";
import { sidePanelLiveStore } from "@/application/state/sidePanelLiveStore";
import { TerminalFocusSidebar } from "@/components/terminalLayer/TerminalFocusSidebar";
import { TERMINAL_THEMES } from "@/infrastructure/config/terminalThemes";
import { TerminalLayerWorkspaceSection } from "@/components/terminalLayer/TerminalLayerWorkspaceSection";
import { AddToWorkspaceDialog } from "@/components/workspace/AddToWorkspaceDialog";
import { WorkspaceTopTab } from "@/components/top-tabs/TopTabItems";
import { TooltipProvider } from "@/components/ui/tooltip";
import { createTerminalSessionStarters } from "@/components/terminal/runtime/createTerminalSessionStarters";
import { createMockTerminalBackend, createStarterContext, createTermStub } from "@/components/terminal/runtime/testSupport/starterHarness";
import { resolveEffectiveTerminalHost, resolveTerminalSessionHost } from "@/domain/terminalHostResolution";
import { collectSessionIds } from "@/domain/workspace";
import { classifyLocalShellType } from "@/lib/localShell";
import { resolveShellSetting } from "@/lib/useDiscoveredShells";

const hosts = ["Zulu", "Alpha"].map(label => ({
  label, id: label.toLowerCase(), protocol: "local", hostname: "localhost",
  os: "linux", username: "", tags: [],
}));
hosts.push(...Array.from({length: 24}, (_, i) => ({
  ...hosts[0], id: "filler-" + i, label: "Saved shell " + i,
})), { ...hosts[0], id: "last", label: "测试终端", group: "Workgroup", tags: ["last-tag"], username: "test-account" });
const terminalSettings = { localShell: "/bin/bash", localShellArgs: ["--noprofile", "--norc"],
  localStartDir: __REFERENCE_DIR__, startupCommandDelayMs: 0 };
const defaultLocalShell = { terminalSettings };
hosts[0].startupCommand = "printf x >> '" + __REFERENCE_DIR__.replaceAll("'", "'\\''") + "/startup-marker'";
const resolveWorkspaceAppendHost = host => resolveEffectiveTerminalHost({
  host, groupConfigs: [], proxyProfiles: [], validProxyProfileIds: new Set(), defaultLocalShell,
});
const noop = () => {};

function Fixture() {
  const { workspaces, sessions, createWorkspaceFromTargets, appendLocalTerminalToWorkspace,
    appendHostToWorkspace, copyWorkspace, getSessionRestoreCwd, updateSessionRestoreCwd, updateSessionStatus,
    orderedTabs, renameSessionInline, submitWorkspaceRename, setWorkspaceFocusedSession, reorderWorkspaceSessions,
    toggleWorkspaceViewMode, updateSplitSizes, closeSessions, removeSessionFromWorkspace } = useSessionState({ persistSessionRestore: false });
  const active = useActiveTabId();
  const [sidebarId,setSidebarId] = useState(null);
  window.showReferenceFocusSidebar = setSidebarId;
  const sidebarWorkspace = workspaces.find(workspace => workspace.id === sidebarId);
  const [showWorkspaceSection, setShowWorkspaceSection] = useState(false);
  const activeWorkspace = workspaces.find(w => w.id === active);
  useEffect(() => {
    if (showWorkspaceSection) sidePanelLiveStore.update({
      ...sidePanelLiveStore.getSnapshot(), activeWorkspace, focusedSessionId: activeWorkspace?.focusedSessionId ?? null,
    });
  }, [showWorkspaceSection, activeWorkspace]);
  window.closeAllWorkspacePanes = ids => {
    setShowWorkspaceSection(true);
    closeSessions(ids);
  };
  const { t } = useI18n();
  const [isQuickSwitcherOpen, setIsQuickSwitcherOpen] = useState(false);
  window.openQuickSwitcher = () => setIsQuickSwitcherOpen(true);
  const [addToWorkspaceDialog, setAddToWorkspaceDialog] = useState(null);
  useEffect(() => {
    const executeHotkeyAction = (action,event) => executeHotkeyActionImpl(() => ({
      settings:{showSftpTab:false}, orderedTabs:[], editorTabs:[], isQuickSwitcherOpen,
      setIsQuickSwitcherOpen, setAddToWorkspaceDialog,
    }), action,event);
    const onKey = event => handleGlobalHotkeyKeyDownImpl(() => ({
      executeHotkeyAction, hotkeyScheme:"pc", keyBindings:DEFAULT_KEY_BINDINGS, matchesKeyBinding,
    }), event);
    const onEscape = event => handleEscapeKeyDownImpl(() => ({isQuickSwitcherOpen,setIsQuickSwitcherOpen}), event);
    window.addEventListener("keydown",onKey,true);
    window.addEventListener("keydown",onEscape);
    return () => {
      window.removeEventListener("keydown",onKey,true);
      window.removeEventListener("keydown",onEscape);
    };
  },[isQuickSwitcherOpen]);
  useEffect(() => {
    createWorkspaceFromTargets([{kind: "local"}], "Target");
    createWorkspaceFromTargets([{kind: "local"}], "Other");
  }, [createWorkspaceFromTargets]);
  window.startReferencePty = async sid => {
    const session = sessions.find(s => s.id === sid);
    const host = resolveTerminalSessionHost({ session, hosts, groupConfigs: [], proxyProfiles: [],
      localOs: "linux", defaultLocalShell });
    const terminalBackend = createMockTerminalBackend({
      startLocalSession: options => window.referencePty.start(options),
      writeToSession: (id, data) => window.referencePty.write(id, data),
    });
    const ctx = createStarterContext({ host, sessionId: sid, terminalSettings, terminalBackend,
      setError: message => { throw Error(message); } });
    await createTerminalSessionStarters(ctx).startLocal(createTermStub());
  };
  const currentCopyContext = React.useRef(null);
  currentCopyContext.current = {classifyLocalShellType, collectSessionIds, copyWorkspace, discoveredShells: [],
    getSessionRestoreCwd, resolveShellSetting, sessions, terminalSettings, workspaces};
  window.workspaceCopy = {
    configure(id, sourceIds) {
      submitWorkspaceRename(id, "Shells in three directories");
      renameSessionInline(sourceIds[1], "Named pane");
      setWorkspaceFocusedSession(id, sourceIds[2]);
      reorderWorkspaceSessions(id, sourceIds[2], sourceIds[0], "before");
      updateSplitSizes(id, workspaces.find(w => w.id === id).root.id, [1, 2, 3]);
      createWorkspaceFromTargets([{kind: "local"}], "Right neighbor");
    },
    updateTrackedCwd(id, cwd) {
      updateSessionStatus(id, "connected");
      updateSessionRestoreCwd(id, cwd);
    },
    toggleWorkspaceViewMode,
    snapshot(id) {
      const workspace = workspaces.find(w => w.id === id);
      return {active, order: orderedTabs, workspace,
        panes: collectSessionIds(workspace.root).map(sid => sessions.find(s => s.id === sid))};
    },
  };
  window.state = { active, sessions: sessions.map(s => s.id), workspaces: workspaces.map(ws => ({
    title: ws.title, id: ws.id, viewMode: ws.viewMode, focused: ws.focusedSessionId,
    focusOrder: ws.focusSessionOrder, rootType: ws.root.type, direction: ws.root.direction,
    sizes: ws.root.sizes, panes: collectSessionIds(ws.root).map(id => {
      const session = sessions.find(s => s.id === id);
      return { id, hostId: session?.hostId, workspaceId: session?.workspaceId };
    }),
  })) };
  return <>
    <div style={{display: "flex", height: 36}}>
      {orderedTabs.map(id => workspaces.find(ws => ws.id === id)).filter(Boolean).map(ws => <WorkspaceTopTab key={ws.id} workspace={ws}
        workspaceSessionIds={collectSessionIds(ws.root)} workspaceSessions={sessions.filter(s => s.workspaceId === ws.id)}
        paneCount={collectSessionIds(ws.root).length} shiftStyle={{}} t={t}
        onRenameWorkspace={noop} onCopyWorkspace={id => copyWorkspaceWithCurrentShellImpl(() => currentCopyContext.current, id)} onCloseWorkspace={noop} renderBulkCloseItems={noop}
        onDetachSessionFromWorkspace={(_workspaceId, sessionId) => removeSessionFromWorkspace(sessionId)}
        onRequestAddToWorkspace={workspaceId => setAddToWorkspaceDialog({mode: "append", workspaceId})} />)}
    </div>
    {sidebarWorkspace && <div style={{position:"absolute",left:10,top:40,height:550,zIndex:100}}>
      <TerminalFocusSidebar activeWorkspace={sidebarWorkspace} focusedSessionId={sidebarWorkspace.focusedSessionId}
        sessions={sessions} sessionHostsMap={new Map()} resolvedPreviewTheme={TERMINAL_THEMES[0]} t={t}
        onCloseSession={noop} onSubmitSessionRename={noop} onSetWorkspaceFocusedSession={setWorkspaceFocusedSession}
        onReorderWorkspaceSessions={reorderWorkspaceSessions} />
    </div>}
    {showWorkspaceSection && <div style={{position: "absolute", inset: "36px 0 0", display: "flex"}}>
      <TerminalLayerWorkspaceSection ctx={{activeTabId: active, TerminalPanesHost: noop, t, sessions, activeResizers: [],
        keyBindings: DEFAULT_KEY_BINDINGS, hotkeyScheme: "pc",
        onRequestAddToWorkspace: workspaceId => setAddToWorkspaceDialog({mode: "append", workspaceId})}} />
    </div>}
    {addToWorkspaceDialog && (/* APPVIEW_WORKSPACE_DIALOG */)}
    {isQuickSwitcherOpen && <QuickSwitcherOverlay hosts={hosts} sessions={sessions} workspaces={workspaces}
      isOpen showSftpTab={false} onSelect={noop} onSelectTab={noop} onClose={() => setIsQuickSwitcherOpen(false)}
      onCreateWorkspace={/* APPVIEW_CREATE_HANDLER */} />}
  </>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture /></TooltipProvider></I18nProvider>);
