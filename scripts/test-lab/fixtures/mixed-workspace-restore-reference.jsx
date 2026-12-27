import React from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import Terminal from "@/components/Terminal";
import {publishSessionSnapshot, getSessionSnapshot} from "@/application/state/sessionSnapshotStore";
import {DEFAULT_KEY_BINDINGS} from "@/domain/models/keyBindings";
import {useSessionState} from "@/application/state/useSessionState";
import {useActiveTabId} from "@/application/state/activeTabStore";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {sessionRestoreStorage} from "@/application/state/sessionRestoreStorage";
import {resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";

const temporary={...__LAB_HOST__,id:"temporary-ssh",ephemeral:true,label:"Private ephemeral endpoint"};
const local={id:"permanent-local",label:"Saved Local",hostname:"localhost",username:"",protocol:"local",os:"linux",
  tags:[],localShell:"/bin/sh"};
const settings={...normalizeTerminalSettings({}),verifyHostKeys:false,startupCommandDelayMs:0};
const empty=[];
setVaultInitialized(true);
function Fixture(){
  const s=useSessionState({persistSessionRestore:true});
  const active=useActiveTabId(), ws=s.workspaces[0];
  React.useLayoutEffect(()=>{
    publishSessionSnapshot({...getSessionSnapshot(),sessions:s.sessions,workspaces:s.workspaces});
  },[s.sessions,s.workspaces]);
  const saved=s.sessions.filter(v=>!v.ephemeralHost);
  const ephemeral=s.sessions.find(v=>v.ephemeralHost);
  window.mixed=()=>({active,live:s.sessions.map(v=>({id:v.id,status:v.status})),ws,
                     persisted:sessionRestoreStorage.read()});
  return <><header>
    <button onClick={()=>s.connectToHost(temporary)}>Temporary</button>
    <button onClick={()=>s.splitSession(ephemeral.id,"vertical")}>Split</button>
    <button onClick={()=>{s.appendLocalTerminalToWorkspace(ws.id,{shell:"/bin/sh"});s.appendHostToWorkspace(ws.id,local);}}>Add</button>
    <button onClick={()=>s.setWorkspaceFocusedSession(ws.id,ephemeral.id)}>Focus temporary</button>
    <button onClick={()=>s.setWorkspaceFocusedSession(ws.id,saved.at(-1).id)}>Focus saved</button>
    <button onClick={()=>s.closeSession(saved.at(-1).id)}>Close last</button>
  </header><main style={{display:"grid",gridTemplateColumns:"repeat(2,1fr)"}}>
    {s.sessions.map(session=><section key={session.id} data-sid={session.id} style={{height:200}}>
      <Terminal sessionId={session.id} host={resolveTerminalSessionHost({session,hosts:[temporary,local],
        groupConfigs:[],proxyProfiles:[],localOs:"linux"})} restoreState={session.restoreState}
        reuseConnectionFromSessionId={session.reuseConnectionFromSessionId}
        inWorkspace={!!session.workspaceId} workspaceId={session.workspaceId}
        onCloseSession={s.closeSession} keyBindings={DEFAULT_KEY_BINDINGS} hotkeyScheme="pc"
        shellType={session.shellType} keys={empty} identities={empty} snippets={empty}
        isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={settings} onStatusChange={s.updateSessionStatus}/>
    </section>)}</main></>;
}
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>);
