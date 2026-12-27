import React, {useEffect, useRef, useState} from "react";
import {createRoot} from "react-dom/client";
import {Terminal} from "@xterm/xterm";
import {handleConnectToHostImpl} from "@/application/app/AppHandlers";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {useSessionState} from "@/application/state/useSessionState";
import {useTerminalBackend} from "@/application/state/useTerminalBackend";
import {AddToWorkspaceDialog} from "@/components/workspace/AddToWorkspaceDialog";
import {createTerminalSessionStarters} from "@/components/terminal/runtime/createTerminalSessionStarters";
import {createStarterContext} from "@/components/terminal/runtime/testSupport/starterHarness";
import {resolveEffectiveTerminalHost, resolveTerminalSessionHost} from "@/domain/terminalHostResolution";
import {resolveHostAuth} from "@/domain/sshAuth";

const root = __PROBE_DIR__;
const variable = "NETCATTY_LOCAL_ENV_PROBE";
const groupConfigs = [{path:"Probe",environmentVariables:[{name:"HOME",value:root+"/group-home"},
  {name:variable,value:"group-value"}]}];
const settings = {localShell:"/bin/bash",localShellArgs:["--noprofile","--norc"],
  localStartDir:"~",terminalEmulationType:"vt100",startupCommandDelayMs:200};
const defaultLocalShell = {terminalSettings:settings};
const hosts = ["saved","append","create"].map(id => ({
  id,label:id,protocol:"local",hostname:"localhost",os:"linux",username:"",tags:[],group:"Probe",
  localShell:"/bin/bash",localShellArgs:["--noprofile","--norc"],localStartDir:"~",
  startupCommand:"printenv HOME "+variable+" > '"+root+"/startup-"+id+"'",
}));
const resolveWorkspaceAppendHost = host => resolveEffectiveTerminalHost({host,groupConfigs,proxyProfiles:[],defaultLocalShell});
const noop = () => {};

function Fixture() {
  const {sessions,workspaces,connectToHost,appendHostToWorkspace,appendLocalTerminalToWorkspace,createWorkspaceFromTargets}
    = useSessionState({persistSessionRestore:false});
  const terminalBackend = useTerminalBackend();
  const [addToWorkspaceDialog,setAddToWorkspaceDialog] = useState(null);
  const started = useRef(new Set());
  const launchSaved = () => handleConnectToHostImpl(() => ({
    connectToHost,resolveEffectiveHost:resolveWorkspaceAppendHost,resolveHostAuth,
    addConnectionLog:noop,identities:[],keys:[],discoveredShells:[],terminalSettings:settings,
    systemInfoRef:{current:{username:"local",hostname:"localhost"}},
  }),hosts[0]);
  useEffect(() => {createWorkspaceFromTargets([{kind:"local"}],"Destination");},[createWorkspaceFromTargets]);
  useEffect(() => {
    for (const session of sessions) {
      if (!hosts.some(h => h.id === session.hostId) || started.current.has(session.id)) continue;
      started.current.add(session.id);
      const host = resolveTerminalSessionHost({session,hosts,groupConfigs,proxyProfiles:[],localOs:"linux",defaultLocalShell});
      const display = new Terminal();
      const element = document.createElement("section");
      document.querySelector("#terminals").appendChild(element);
      display.open(element);
      window.facts[session.hostId] = {id:session.id,groupEnv:host.environmentVariables,startup:host.startupCommand ?? null};
      const ctx = createStarterContext({host,sessionId:session.id,terminalSettings:settings,terminalBackend,
        setError:message => {window.facts[session.hostId].error = message;}});
      createTerminalSessionStarters(ctx).startLocal(display).catch(e => {window.facts[session.hostId].error=String(e);});
    }
  },[sessions,terminalBackend]);
  return <>
    <button onClick={launchSaved}>Connect saved</button>
    <button disabled={!workspaces.length} onClick={() => setAddToWorkspaceDialog({mode:"append",workspaceId:workspaces[0].id})}>Append picker</button>
    <button onClick={() => setAddToWorkspaceDialog({mode:"create"})}>Create picker</button>
    {addToWorkspaceDialog && (/* APPVIEW_DIALOG */)}
    <div id="terminals" style={{height:150,overflow:"hidden"}}/>
  </>;
}
window.facts={};
createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><Fixture/></I18nProvider>);
