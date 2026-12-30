import React, {useEffect, useState} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider, useI18n} from "@/application/i18n/I18nProvider";
import {useSessionState} from "@/application/state/useSessionState";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {terminalReconnectRegistry} from "@/application/state/terminalReconnectRegistry";
import {useActiveTabId} from "@/application/state/activeTabStore";
import {copySessionWithCurrentShellImpl, duplicateSessionWithCurrentShellImpl, copySessionToNewWindowWithCurrentShellImpl} from "@/application/app/AppHandlers";
import Terminal from "@/components/Terminal";
import {TerminalFocusSidebar} from "@/components/terminalLayer/TerminalFocusSidebar";
import {SessionTopTab} from "@/components/top-tabs/TopTabItems";
import {ContextMenuItem,ContextMenuSeparator} from "@/components/ui/context-menu";
import {TooltipProvider} from "@/components/ui/tooltip";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {netcattyBridge} from "@/infrastructure/services/netcattyBridge";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";

import {DEFAULT_TERMINAL_SETTINGS_SNAPSHOT,publishTerminalSettingsSnapshot} from "@/application/state/terminalSettingsStore";
import {DEFAULT_KEY_BINDINGS} from "@/domain/models/keyBindings";
import {resolveKeyBindings} from "@/domain/customKeyBindings";
if(location.search.includes("focusRows")) {
  publishTerminalSettingsSnapshot({...DEFAULT_TERMINAL_SETTINGS_SNAPSHOT, hotkeyScheme:"pc",
    keyBindings:resolveKeyBindings(DEFAULT_KEY_BINDINGS, {"close-session":{pc:"F7"},"close-tab":{pc:"F8"}})});
}

setVaultInitialized(true);
const empty = [], noop = () => {};
const terminalSettings = {...normalizeTerminalSettings({}), verifyHostKeys:false, startupCommandDelayMs:0};
const protocol = new URLSearchParams(location.search).get("protocol");
const ports = JSON.parse(new URLSearchParams(location.search).get("ports"));
const original = /* ROAMING_TEST_HOST */ {id:"server", label:"Loopback", hostname:"127.0.0.1", protocol, os:"linux", tags:[],
  username:"lab", password:"fixture-only",
  singleChannelSsh:true, port:ports[0], startupCommand:"echo ORIGINAL"};
function Fixture() {
  const state = useSessionState({persistSessionRestore:false});
  const active = useActiveTabId();
  const focusRows = location.search.includes("focusRows");
  const other = {...original,id:"other",label:"Background",port:ports[1],startupCommand:"echo BACKGROUND"};
  const [hosts,setHosts] = useState(focusRows ? [original,other] : [original]);
  const [temporaryHosts,setTemporaryHosts] = useState([]);
  const terminalHosts = [...hosts,...temporaryHosts];
  const [behavior,setBehavior] = useState("copy");
  const {t} = useI18n();
  const context = () => ({...state, netcattyBridge, terminalSettings, discoveredShells:[],
    resolveShellSetting:noop, classifyLocalShellType:()=>"posix", hostById:new Map(hosts.map(h=>[h.id,h])),
    terminalHosts, t, toast:{error:console.error}});
  const effective = s => resolveTerminalSessionHost({session:s,hosts:terminalHosts,groupConfigs:[],proxyProfiles:[],localOs:"linux"});
  const workspace = state.workspaces.find(w=>w.id===active);
  window.model = {active, workspaces:state.workspaces, order:state.orderedTabs, sessions:state.sessions.map(s=>({
    id:s.id, status:s.status, workspace:s.workspaceId, name:s.customName, host:effective(s), source:s.reuseConnectionFromSessionId,
    fresh:s.requireFreshConnection, cwd:s.pendingInitialCwd, snapshotPort:s.port, ephemeral:s.ephemeralHost
  }))};
  window.setup = {
    open: () => state.connectToHost(original),
    openWorkspace: () => state.createWorkspaceFromTargets(hosts.map(host=>({kind:"host",host}))),
    activate: state.setActiveTabId,
    reconnect: terminalReconnectRegistry.request,
    reconnectActive: terminalReconnectRegistry.isActive,
    temporary: () => {
      const host={...original,id:"quick-only",label:"Temporary",ephemeral:true,startupCommand:"echo TEMPORARY"};
      setTemporaryHosts([host]);
      return state.connectToHost(host);
    },
    change: version => setHosts(version === "deleted" ? [] : [{...original,
      ...(version === "edited" ? {username: protocol === "ssh" ? "other" : "lab", port:ports[1]} : {}),
      ...(version === "et-edited" ? {port:ports[1],etPort:Number(new URLSearchParams(location.search).get("etAlternate"))} : {}),
      ...(version === "telnet-edited" ? {telnetPort:ports[1]} : {}),
      startupCommand:"echo UPDATED"}]),
    track: (id,path) => state.updateSessionRestoreCwd(id,path),
    doubleClick: setBehavior
  };
  useEffect(() => {
    if (!location.search.includes("peer")) return;
    const off=netcattyBridge.get().onOpenSessionInNewWindow(payload =>
      state.createSessionFromCloneSource(payload.sourceSession,{localShellType:payload.localShellType}));
    window.peerReady=true;
    return off;
  },[state.createSessionFromCloneSource]);
  const orderedTabs=state.orderedTabs, onCloseTabsBatch=noop;
  function renderBulkCloseItems(anchorId) { /* RELEASE_BULK_CLOSE_BODY */ }
  return <><header style={{display:"flex",gap:12}}>
    {state.orderedTabs.map(id=>state.sessions.find(s=>s.id===id)).filter(Boolean).map(s=>{
      return <SessionTopTab key={s.id} session={s} host={hosts[0]} t={t} shiftStyle={{}} tabDoubleClickBehavior={behavior}
        onCloseSession={noop} onRenameSession={noop} renderBulkCloseItems={renderBulkCloseItems}
        onMoveSessionToNewWindow={noop} onConvertSessionToWorkspace={noop} onEditHost={noop}
        onReconnectSession={noop}
        onCopySession={id=>copySessionWithCurrentShellImpl(context,id)}
        onDuplicateSession={id=>duplicateSessionWithCurrentShellImpl(context,id)}
        onCopySessionToNewWindow={id=>copySessionToNewWindowWithCurrentShellImpl(context,id)} />;
    })}</header>
    {focusRows && workspace && <aside style={{height:410,position:"absolute",top:48,left:0,zIndex:1}}>
      <TerminalFocusSidebar activeWorkspace={workspace} focusedSessionId={workspace.focusedSessionId}
        sessions={state.sessions} sessionHostsMap={new Map(state.sessions.map(s=>[s.id,effective(s)]))}
        resolvedPreviewTheme={TERMINAL_THEMES[0]} t={t} onCloseSession={state.closeSession}
        onCopySession={id=>copySessionWithCurrentShellImpl(context,id)}
        onDuplicateSession={id=>duplicateSessionWithCurrentShellImpl(context,id)}
        onCopySessionToNewWindow={id=>copySessionToNewWindowWithCurrentShellImpl(context,id)}
        onDetachSessionFromWorkspace={id=>state.removeSessionFromWorkspace(id)}
        onSetWorkspaceFocusedSession={state.setWorkspaceFocusedSession}
        onSubmitSessionRename={state.renameSessionInline} onReorderWorkspaceSessions={state.reorderWorkspaceSessions}/>
    </aside>}
    {state.sessions.map(s=><section key={s.id} style={{height:410,width:800,marginLeft:workspace?250:0,display:s.id===active || workspace?.focusedSessionId===s.id?"block":"none"}}>
      <Terminal host={effective(s)} sessionId={s.id} keys={empty} identities={empty} snippets={empty}
        startupCommand={s.startupCommand} pendingInitialCwd={s.pendingInitialCwd}
        reuseConnectionFromSessionId={s.reuseConnectionFromSessionId} requireFreshConnection={s.requireFreshConnection}
        isVisible={s.id===active || workspace?.focusedSessionId===s.id} vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={terminalSettings} onStatusChange={state.updateSessionStatus}/>
    </section>)}</>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
