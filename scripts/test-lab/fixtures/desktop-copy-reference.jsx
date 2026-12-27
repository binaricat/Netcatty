import React,{useMemo,useState,useEffect} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider,useI18n} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {SessionTopTab} from "@/components/top-tabs/TopTabItems";
import {useSessionState} from "@/application/state/useSessionState";
import {useActiveTabId} from "@/application/state/activeTabStore";
import {copySessionWithCurrentShellImpl,duplicateSessionWithCurrentShellImpl,copySessionToNewWindowWithCurrentShellImpl} from "@/application/app/AppHandlers";
import {netcattyBridge} from "@/infrastructure/services/netcattyBridge";
import {resolveTerminalSessionHost,resolveEffectiveTerminalHost} from "@/domain/terminalHostResolution";
import {sanitizeRdpConfig,sanitizeVncConfig,isRemoteDesktopProtocol,resolveRemoteDesktopConnectionSpec} from "@/domain/remoteDesktop";
import {RemoteDesktopPane} from "@/components/remoteDesktop/RemoteDesktopPane";

const empty=[], noop=()=>{}, applySessionFontSizeToHost=h=>h, detectLocalOs=()=>"linux";
const groupConfigs=empty,proxyProfiles=empty,proxyProfileIdSet=new Set(),defaultLocalShell=undefined;
function Fixture() {
  const state=useSessionState({persistSessionRestore:false}),active=useActiveTabId(),{t}=useI18n();
  const [hosts,setHosts]=useState([]),[behavior,setBehavior]=useState("copy");
  const {sessions}=state;
  // The harness inserts the exact sessionHostsMap from the reference TerminalLayer JSX.
  /* SESSION_HOSTS */
  const context=()=>({...state,netcattyBridge,terminalSettings:{},discoveredShells:[],resolveShellSetting:noop,
    classifyLocalShellType:()=>"posix",hostById:new Map(hosts.map(h=>[h.id,h])),terminalHosts:hosts,t});
  window.setup={
    catalog:setHosts,
    open:kind=>state.connectToHostRemoteDesktop(hosts[0],kind),
    double:setBehavior,
    snapshot:()=>({active, sessions:sessions.map(s=>{
      const spec=resolveRemoteDesktopConnectionSpec(sessionHostsMap.get(s.id),s.protocol);
      return {id:s.id,proto:s.protocol,status:s.status,savedPort:s.port,actualPort:spec.port,
        hasConfig:!!(s.vncConfig||s.rdpConfig),companion:!!s.remoteDesktopCompanion,
        tunnel:spec.tunnelViaHostSsh,fresh:!!s.requireFreshConnection,source:s.reuseConnectionFromSessionId};
    })})
  };
  useEffect(()=>{
    if (!location.search.includes("peer")) return;
    const off=netcattyBridge.get().onOpenSessionInNewWindow(payload=>
      state.createSessionFromCloneSource(payload.sourceSession,{localShellType:payload.localShellType}));
    window.peerReady=true;
    return off;
  },[state.createSessionFromCloneSource]);
  return <><header style={{display:"flex",position:"relative",zIndex:2}}>
    {sessions.map(s=><SessionTopTab key={s.id} session={s} host={hosts[0]} t={t} shiftStyle={{}}
      isActive={s.id===active} tabDoubleClickBehavior={behavior} renderBulkCloseItems={noop} onRenameSession={noop}
      onCloseSession={state.closeSession} onCopySession={id=>copySessionWithCurrentShellImpl(context,id)}
      onDuplicateSession={id=>duplicateSessionWithCurrentShellImpl(context,id)}
      onCopySessionToNewWindow={id=>copySessionToNewWindowWithCurrentShellImpl(context,id)}/>)}
    </header>{sessions.filter(s=>s.protocol==="vnc" || location.search.includes("liveRdp")).map(s=><div key={s.id} style={{width:800,height:490,display:active===s.id?"block":"none"}}>
      <RemoteDesktopPane sessionId={s.id} protocol={s.protocol} host={sessionHostsMap.get(s.id)} keys={empty} identities={empty}
        isVisible={active===s.id} isFocused={active===s.id} onCloseSession={state.closeSession} onStatusChange={state.updateSessionStatus}/>
    </div>)}</>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
