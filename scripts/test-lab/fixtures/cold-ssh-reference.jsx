import React, {useState,useCallback,useEffect} from "react";
import {createRoot} from "react-dom/client";
import {activeTabStore,useActiveTabId} from "@/application/state/activeTabStore";
import {TerminalPanesHost} from "@/components/terminalLayer/TerminalLayerSupport";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import {resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {createHostTerminalSession} from "@/application/state/sessionFactories";
import {terminalReconnectRegistry} from "@/application/state/terminalReconnectRegistry";
import {createInitialRestoredSessionState,updateRestoredSessionStatusState} from "@/application/state/sessionRestoreState";
import {buildSessionRestorePayload} from "@/domain/sessionRestore";

const original=__LAB_HOST__, query=new URLSearchParams(location.search);
setVaultInitialized(false);
const empty=[],blankMap=new Map(),handlersRef={current:new Map()},noop=()=>{};
const settings={...normalizeTerminalSettings({}), verifyHostKeys:false, startupCommandDelayMs:0,
                sshAutoReconnectEnabled:query.has("retry"),sshAutoReconnectInterval:5};
const ids=query.has("multi")?["solo","duplicate","focus-1","focus-2","split-1","split-2","orphan","failed"]:["solo","failed"];
const helperHost=(id)=>({...original,id:id==="orphan"||id==="failed"?id:"saved",label:id,
    port:id==="failed"?Number(query.get("failed")):Number(query.get("server"))});
const hosts=[{...helperHost("saved"),startupCommand:'echo "$SSH_CONNECTION $(tty)" >> /tmp/netcatty-cold-starts'},helperHost("failed")];
function workspace(id,mode){
  const children=[1,2].map(i=>({type:"pane",id:id+"-node-"+i,sessionId:id+"-"+i}));
  return {id,title:id,viewMode:mode,focusedSessionId:children[0].sessionId,root:{id:id+"-root",type:"split",direction:"vertical",children}};
}
const style = `[data-session-id][inert]{visibility:hidden}[data-session-id]{position:absolute}
.absolute{position:absolute}.z-10{z-index:10}.inset-0{inset:0}`;
function Fixture(){
  const active=useActiveTabId();
  const [hydrated,setHydrated]=useState(false);
  const [restored]=useState(()=>{
    const sessions=ids.map(id=>({...createHostTerminalSession(id,helperHost(id)),
      workspaceId:/^(focus-|split-)/.test(id)?id.split("-")[0]:undefined,
      ...(id==="duplicate"?{requireFreshConnection:true}:{}),lastCwd:"/srv/source work"}));
    const workspaces=query.has("multi")?[workspace("focus","focus"),workspace("split","split")]:[];
    const payload=buildSessionRestorePayload({sessions,workspaces,
      tabOrder:query.has("multi")?["solo","duplicate","focus","split","orphan","failed"]:["solo","failed"],activeTabId:"vault"});
    activeTabStore.setActiveTabId("vault");
    return createInitialRestoredSessionState({restoreEnabled:!query.has("off"),payload});
  });
  const [sessions,setSessions]=useState(restored.sessions);
  const [workspaces,setWorkspaces]=useState(restored.workspaces);
  const onStatusChange=useCallback((id,status)=>setSessions(rows=>updateRestoredSessionStatusState(rows,id,status)),[]);
  const hostMap=new Map(hosts.map(h=>[h.id,h]));
  const bySession=new Map(sessions.map(session=>[session.id,resolveTerminalSessionHost({session,hosts,
    groupConfigs:[],proxyProfiles:[],localOs:"linux",defaultLocalShell:{terminalSettings:settings}})]));
  const rectangles={};
  ids.filter(id=>id.startsWith("focus-")||id.startsWith("split-")).forEach((id,i)=>{rectangles[id]={x:i%2*450,y:0,w:450,h:520};});
  window.cold=()=>({statuses:Object.fromEntries(sessions.map(s=>[s.id,s.status])),active:activeTabStore.getActiveTabId()});
  return <><style>{style}</style><header>
    <button onClick={()=>{setVaultInitialized(true);setHydrated(true);}}>Hydrate</button>
    <button onClick={()=>activeTabStore.setActiveTabId("focus")}>Focus</button>
    <button onClick={()=>activeTabStore.setActiveTabId("split")}>Split</button>
    <button onClick={()=>activeTabStore.setActiveTabId("solo")}>Solo</button>
    <button onClick={()=>activeTabStore.setActiveTabId("orphan")}>Orphan</button>
    <button onClick={()=>terminalReconnectRegistry.request("failed")}>Retry failed</button>
  </header><div style={{position:"relative",width:900,height:520}}>
    <TerminalPanesHost sessions={sessions} sessionHostsMap={bySession} sessionChainHostsMap={blankMap}
      sessionSudoAutofillPasswordsMap={blankMap} sessionSudoAutofillCandidatesMap={blankMap}
      resolvedSessionHostIds={new Set(ids)} workspaceById={new Map(workspaces.map(w=>[w.id,w]))}
      workspaceRectsById={new Map(workspaces.map(w=>[w.id,rectangles]))} isTerminalLayerVisible={active!=="vault"} isVaultInitialized={hydrated}
      workspaceFocusHandlersRef={handlersRef} workspaceBroadcastHandlersRef={handlersRef}
      splitHorizontalHandlersRef={handlersRef} splitVerticalHandlersRef={handlersRef}
      resolveSessionAppearance={()=>({theme:TERMINAL_THEMES[0],themeId:TERMINAL_THEMES[0].id})}
      onMagnifyTerminalPane={noop} onTerminalPaneInteraction={noop} onStatusChange={onStatusChange}
      hostMap={hostMap} keys={empty} identities={empty} snippets={empty} knownHosts={empty}
      keyBindings={empty} terminalFontFamilyId="menlo" fontSize={14} terminalTheme={TERMINAL_THEMES[0]}
      terminalSettings={settings} restoreTerminalCwd />
    </div></>;
}

createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);