import React, {useState,useCallback} from "react";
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
import {createInitialRestoredSessionState,updateRestoredSessionStatusState} from "@/application/state/sessionRestoreState";
import {buildSessionRestorePayload} from "@/domain/sessionRestore";

const original=__LAB_HOST__, query=new URLSearchParams(location.search);
setVaultInitialized(false);
const empty=[],blankMap=new Map(),handlersRef={current:new Map()},noop=()=>{};
const settings={...normalizeTerminalSettings({}), startupCommandDelayMs:0};
const ids=["telnet","serial","omitted"];
const byId=new Map(original.map(h=>[h.id,h]));
const hosts=original.filter(h=>h.id!=="omitted").map(h=>h.id==="serial"?{...h, hostname:"/dev/removed-after-save",serialConfig:{...h.serialConfig,path:"/dev/removed-after-save",baudRate:9600},startupCommand:"STORED-SERIAL-AFTER-EDIT"}:h);
const style = `[data-session-id][inert]{visibility:hidden}[data-session-id]{position:absolute}
.absolute{position:absolute}.z-10{z-index:10}.inset-0{inset:0}`;
function Fixture(){
  const active=useActiveTabId();
  const [hydrated,setHydrated]=useState(false);
  const [restored]=useState(()=>{
    const sessions=ids.map(id=>({...createHostTerminalSession(id,byId.get(id)),workspaceId:id==="serial"?"ports":undefined}));
    const workspaces=[{id:"ports",title:"Ports",viewMode:"focus",focusedSessionId:"serial",root:{type:"pane",id:"leaf",sessionId:"serial"}}];
    const payload=buildSessionRestorePayload({sessions,workspaces,tabOrder:["telnet","ports","omitted"],activeTabId:"vault"});
    activeTabStore.setActiveTabId("vault");
    return createInitialRestoredSessionState({restoreEnabled:!query.has("off"),payload});
  });
  const [sessions,setSessions]=useState(restored.sessions);
  const workspaces=restored.workspaces;
  const onStatusChange=useCallback((id,status)=>setSessions(rows=>updateRestoredSessionStatusState(rows,id,status)),[]);
  const hostMap=new Map(hosts.map(h=>[h.id,h]));
  const bySession=new Map(sessions.map(session=>[session.id,resolveTerminalSessionHost({session,hosts,
    groupConfigs:[],proxyProfiles:[],localOs:"linux",defaultLocalShell:{terminalSettings:settings}})]));
  window.cold=()=>({statuses:Object.fromEntries(sessions.map(s=>[s.id,s.status])),active:activeTabStore.getActiveTabId()});
  return <><style>{style}</style><header>
    <button onClick={()=>{setVaultInitialized(true);setHydrated(true);}}>Hydrate</button>
    <button onClick={()=>activeTabStore.setActiveTabId("ports")}>Saved serial</button>
    <button onClick={()=>activeTabStore.setActiveTabId("telnet")}>Telnet</button>
    <button onClick={()=>activeTabStore.setActiveTabId("omitted")}>Deleted serial</button>
  </header><div style={{position:"relative",width:900,height:520}}>
    <TerminalPanesHost sessions={sessions} sessionHostsMap={bySession} sessionChainHostsMap={blankMap}
      sessionSudoAutofillPasswordsMap={blankMap} sessionSudoAutofillCandidatesMap={blankMap}
      resolvedSessionHostIds={new Set(ids)} workspaceById={new Map(workspaces.map(w=>[w.id,w]))}
      workspaceRectsById={blankMap} isTerminalLayerVisible={active!=="vault"} isVaultInitialized={hydrated}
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
