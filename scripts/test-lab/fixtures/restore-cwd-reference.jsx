import React from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import Terminal from "@/components/Terminal";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";
import {createHostTerminalSession} from "@/application/state/sessionFactories";
import {resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {buildSessionRestorePayload} from "@/domain/sessionRestore";
import {createInitialRestoredSessionState} from "@/application/state/sessionRestoreState";
import {terminalReconnectRegistry} from "@/application/state/terminalReconnectRegistry";
setVaultInitialized(true);
const params = new URLSearchParams(location.search);
const settings={...normalizeTerminalSettings({}),verifyHostKeys:false,startupCommandDelayMs:0};
const fixture = {...__LAB_HOST__, ...(params.has("network") ? {deviceType:"network"} : {})};
const original = createHostTerminalSession("source",fixture);
const saved=buildSessionRestorePayload({sessions:[{...original,lastCwd:params.get("cwd"),
  requireFreshConnection:params.has("fresh")}],workspaces:[],tabOrder:[original.id],activeTabId:original.id});
const session=createInitialRestoredSessionState({restoreEnabled:true,payload:saved}).sessions[0];
const host=resolveTerminalSessionHost({session,hosts:params.has("deleted")?[]:[fixture],groupConfigs:[],proxyProfiles:[],localOs:"linux"});
const empty=[];
function Fixture(){
  return <><button onClick={()=>terminalReconnectRegistry.request(session.id)}>Reconnect</button>
    <section style={{height:520,width:900}}><Terminal host={host} sessionId={session.id} keys={empty} identities={empty}
    snippets={empty} restoreState={session.restoreState} lastCwd={session.lastCwd} requireFreshConnection={session.requireFreshConnection}
    restoreTerminalCwd isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
    terminalTheme={TERMINAL_THEMES[0]} terminalSettings={settings}
    onStatusChange={(_id,status)=>{window.statusNow=status;}}/></section></>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
