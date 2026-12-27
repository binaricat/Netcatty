import React, {useState,useCallback,useEffect} from "react";
import {createRoot} from "react-dom/client";
import {activeTabStore} from "@/application/state/activeTabStore";
import {TerminalPanesHost} from "@/components/terminalLayer/TerminalLayerSupport";
import {netcattyBridge} from "@/infrastructure/services/netcattyBridge";
import {useSessionState} from "@/application/state/useSessionState";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import Terminal from "@/components/Terminal";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import {resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {createHostTerminalSession} from "@/application/state/sessionFactories";
import {shouldAutoReconnectAfterExit,shouldContinueAutoReconnectAfterFailure} from "@/application/state/terminalAutoReconnect";
import {terminalReconnectRegistry} from "@/application/state/terminalReconnectRegistry";
import {createInitialRestoredSessionState,updateRestoredSessionStatusState} from "@/application/state/sessionRestoreState";
import {buildSessionRestorePayload} from "@/domain/sessionRestore";
import {createCopiedTerminalSessionClone,createSplitTerminalSessionClone} from "@/application/state/terminalConnectionReuse";
import {splitSessionWithCurrentShellImpl,copySessionWithCurrentShellImpl,duplicateSessionWithCurrentShellImpl,copySessionToNewWindowWithCurrentShellImpl} from "@/application/app/AppHandlers";

import { Terminal as XTerm } from "@xterm/xterm";
if (__FORCE_PROMPT__ !== null) {
  const open = XTerm.prototype.open;
  XTerm.prototype.open = function(...args) { window.activeXTerm = this; return open.apply(this,args); };
}
setVaultInitialized(true);
const root = __LAB_DIR__;
const quote = s => "'" + s.replaceAll("'", "'\\''") + "'";
const record = v => "printf '%s\\n' " + quote(v) + " >> " + quote(root + "/startup") + "; pwd -P >> " + quote(root + "/startup-cwds");
const original = __SPLIT_REMOTE__ || {id:"vault-local",label:"Saved local",username:"",hostname:"localhost",os:"linux",protocol:"local",
  tags:[], localShell:"/bin/bash",localShellArgs:["--noprofile","--norc"],localStartDir:root,startupCommand:record("original")};
const settings = {...normalizeTerminalSettings(__FORCE_PROMPT__ === null ? {} : {forcePromptNewLine: __FORCE_PROMPT__}), ...(__SPLIT_REMOTE__ ? {verifyHostKeys:false} : {}), startupCommandDelayMs:0, sshAutoReconnectEnabled:true, sshAutoReconnectInterval:5};
const empty=[], noop=()=>{};
let trackedCwd, restartSource;
window.localRetryEligibility = () => ({
  error:shouldAutoReconnectAfterExit({evt:{reason:"error"},host:original,terminalSettings:settings,hasEverConnected:true}),
  closed:shouldAutoReconnectAfterExit({evt:{reason:"closed"},host:original,terminalSettings:settings,hasEverConnected:true}),
  loop:shouldContinueAutoReconnectAfterFailure({host:original,terminalSettings:settings,loopActive:true}),
});

const blankMap=new Map(), handlersRef={current:blankMap};
const ids=["solo","focus-1","focus-2","split-1","split-2"];
function workspace(id,mode) {
  const children=[1,2].map(i=>({type:"pane",id:id+"-node-"+i,sessionId:id+"-"+i}));
  return {id, title:id,viewMode:mode,focusedSessionId:children[0].sessionId,
    root:{id:id+"-root",type:"split",direction:"vertical",children}};
}
function RestoredPanes() {
  const hosts=ids.map(id=>({...original,id,label:id,startupCommand:record(id)}));
  const [restored] = useState(()=>{
    const sessions=hosts.map(host=>({...createHostTerminalSession(host.id,host),
      workspaceId:host.id==="solo"?undefined:host.id.split("-")[0],lastCwd:root+"/child"}));
    const workspaces=[workspace("focus","focus"),workspace("split","split")];
    return createInitialRestoredSessionState({restoreEnabled:true,payload:buildSessionRestorePayload({
      sessions,workspaces,tabOrder:["solo","focus","split"],activeTabId:"focus"})});
  });
  const [workspaces,setWorkspaces]=useState(restored.workspaces);
  const [sessions,setSessions]=useState(restored.sessions);
  const onStatusChange=useCallback((id,status)=>setSessions(items=>updateRestoredSessionStatusState(items,id,status)),[]);
  const hostMap=new Map(hosts.map(h=>[h.id,h]));
  const bySession=new Map(sessions.map(session=>[session.id,resolveTerminalSessionHost({session,hosts,
    groupConfigs:[],proxyProfiles:[],localOs:"linux",defaultLocalShell:{terminalSettings:settings}})]));
  const rectangles={};
  ids.slice(1).forEach((id,i)=>{rectangles[id]={x:i%2*450,y:0,w:450,h:520};});
  return <><header><button onClick={()=>activeTabStore.setActiveTabId("solo")}>Solo tab</button>
    <button onClick={()=>activeTabStore.setActiveTabId("split")}>Split tab</button>
    <button onClick={()=>setWorkspaces(items=>items.map(w=>w.id==="focus"?{...w,focusedSessionId:"focus-2"}:w))}>Other focus pane</button>
    </header><div style={{position:"relative",width:900,height:520}}>
    <TerminalPanesHost sessions={sessions} sessionHostsMap={bySession} sessionChainHostsMap={blankMap}
      sessionSudoAutofillPasswordsMap={blankMap} sessionSudoAutofillCandidatesMap={blankMap}
      resolvedSessionHostIds={new Set(ids)} workspaceById={new Map(workspaces.map(w=>[w.id,w]))}
      workspaceRectsById={new Map(workspaces.map(w=>[w.id,rectangles]))} isTerminalLayerVisible isVaultInitialized
      workspaceFocusHandlersRef={handlersRef} workspaceBroadcastHandlersRef={handlersRef}
      splitHorizontalHandlersRef={handlersRef} splitVerticalHandlersRef={handlersRef}
      resolveSessionAppearance={()=>({theme:TERMINAL_THEMES[0],themeId:TERMINAL_THEMES[0].id})}
      onMagnifyTerminalPane={noop} onTerminalPaneInteraction={noop} onStatusChange={onStatusChange}
      hostMap={hostMap} keys={empty} identities={empty} snippets={empty} knownHosts={empty}
      keyBindings={empty} terminalFontFamilyId="menlo" fontSize={14} terminalTheme={TERMINAL_THEMES[0]}
      terminalSettings={settings} restoreTerminalCwd />
    </div></>;
}

function PeerReceiver({setSession}) {
  const {sessions,createSessionFromCloneSource} = useSessionState({persistSessionRestore:false});
  useEffect(()=>{
    const off = netcattyBridge.get().onOpenSessionInNewWindow(payload=>{
      createSessionFromCloneSource(payload.sourceSession,{localShellType:payload.localShellType});
    });
    window.peerReady = true;
    return off;
  },[createSessionFromCloneSource]);
  useEffect(()=>{if (sessions.length) setSession(sessions.at(-1));},[sessions,setSession]);
  return null;
}

function Fixture() {
  const [saved,setSaved] = useState(original), [session,setSession] = useState(null);
  const onStatusChange = useCallback((id,status) => setSession(current=>current && updateRestoredSessionStatusState([current],id,status)[0]),[]);
  const [paneTest,setPaneTest]=useState(false);
  const [generation,setGeneration] = useState(0);
  const host = session && resolveTerminalSessionHost({session,hosts:[saved],groupConfigs:[],proxyProfiles:[],localOs:"linux",
    defaultLocalShell:{terminalSettings:settings}});
  window.state = {id:session?.id, generation, restore:session?.restoreState,status:session?.status,command:host?.startupCommand,
    cwd:session?.localStartDir};
  window.edit = change => {
    const value = change === "updated" ? {startupCommand:record("updated")} :
      change === "directory" ? {localStartDir:root + "/child",startupCommand:record("edited target")} :
      change === "shell" ? {localShell:"/bin/sh",startupCommand:record("edited target")} :
      change === "args" ? {localShellArgs:["-i"],startupCommand:record("edited target")} :
      change === "empty" ? {startupCommand:""} :
      change === "missing-shell" ? {localShell:root+"/shell-link",startupCommand:record("recovered")} : {};
    setSaved({...original,...value});
  };
  window.trackCwd = cwd => {trackedCwd=cwd;};
  const [restoreCwd,setRestoreCwd] = useState(false);
  const clone = (kind,options) => {
    const id = crypto.randomUUID();
    setSession(kind(session,{...options,id}));
    return id;
  };
  const getCtx = () => ({ netcattyBridge, sessions:[session],terminalSettings:settings,discoveredShells:[],
    resolveShellSetting:()=>null,classifyLocalShellType:()=>"posix",
    getSessionRestoreCwd:()=>trackedCwd,hostById:new Map([[saved.id,saved]]),terminalHosts:[saved],
    splitSession:(_sid,_direction,options)=>clone(createSplitTerminalSessionClone,options),
    copySession:(_sid,options)=>clone(createCopiedTerminalSessionClone,options) });
  const restore = (shouldRestoreCwd,fields={}) => {
    setRestoreCwd(shouldRestoreCwd);
    const payload = buildSessionRestorePayload({sessions:[{...restartSource,...fields,lastCwd:root+"/child",startupCommand:record("stale session command")}],workspaces:[],tabOrder:[restartSource.id],activeTabId:restartSource.id});
    const restored = createInitialRestoredSessionState({restoreEnabled:true,payload});
    setSession(restored.sessions[0]); setGeneration(n=>n+1);
  };
  if(paneTest) return <RestoredPanes/>;
  return <>
    {location.search === "?peer" && <PeerReceiver setSession={setSession}/>}
    <header>{[
      ["Restore five",()=>{activeTabStore.setActiveTabId("focus");setPaneTest(true);}],
      ["Leave",()=>{restartSource=session;setSession(null);}], ["Connect",()=>setSession(createHostTerminalSession(crypto.randomUUID(),saved))],
      ["Reconnect",()=>terminalReconnectRegistry.request(session.id)],["Restore",()=>restore(false)],["Restore cwd",()=>restore(true)],
      ["Restore missing args",()=>restore(false,{localShellArgs:undefined})],
      ["Restore empty args",()=>restore(false,{localShellArgs:[]})],
      ["Restore failed",()=>restore(true,{localShell:root+"/shell-link",localShellArgs:original.localShellArgs})],
      ["Split",()=>splitSessionWithCurrentShellImpl(getCtx,session.id,"vertical")],
      ["Copy",()=>copySessionWithCurrentShellImpl(getCtx,session.id)],
      ["Duplicate",()=>duplicateSessionWithCurrentShellImpl(getCtx,session.id)],
      ["New window",()=>copySessionToNewWindowWithCurrentShellImpl(getCtx,session.id)],
    ].map(([label,fn])=><button key={label} onClick={fn}>{label}</button>)}</header>
    {session && <section style={{height:520,width:900}}><Terminal key={session.id + "-" + generation}
      host={host} keys={empty} identities={empty} snippets={empty} sessionId={session.id}
      startupCommand={session.startupCommand} restoreState={session.restoreState} lastCwd={session.lastCwd} shellType={session.shellType}
      restoreTerminalCwd={restoreCwd} isVisible vaultInitializedOverride
      theme="dark" fontFamilyId="menlo" fontSize={14} terminalTheme={TERMINAL_THEMES[0]}
      terminalSettings={settings} onStatusChange={onStatusChange} /></section>}
  </>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
