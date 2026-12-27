import React, {useCallback, useState, useSyncExternalStore} from "react";
import {createRoot} from "react-dom/client";
import {I18nProvider} from "@/application/i18n/I18nProvider";
import {setVaultInitialized} from "@/application/state/vaultInitStore";
import {TooltipProvider} from "@/components/ui/tooltip";
import {ScriptAutomationRoot} from "@/components/scripts/ScriptAutomationRoot";
import {ScriptsSidePanel} from "@/components/ScriptsSidePanel";
import Terminal from "@/components/Terminal";
import {getScriptRuns, pauseScriptRun, resumeScriptRun, runAutomationScript,
        stopScriptRun, subscribeScriptRuns} from "@/application/state/scriptAutomationCoordinator";
import {normalizeTerminalSettings} from "@/domain/models/terminal";
import {TERMINAL_THEMES} from "@/infrastructure/config/terminalThemes";

setVaultInitialized(true);
const host = __SPLIT_REMOTE__;
const settings = {...normalizeTerminalSettings({}), verifyHostKeys:false};
const empty = [];
const noop = () => {};

function Fixture() {
  const [sessionId, setSessionId] = useState(null);
  const [status, setStatus] = useState(null);
  const [panelVisible, setPanelVisible] = useState(true);
  const [scope, setScope] = useState("here");
  const runs = useSyncExternalStore(subscribeScriptRuns, getScriptRuns, getScriptRuns);
  const onStatusChange = useCallback((_, next) => setStatus(next), []);
  window.scriptRuns = getScriptRuns;
  window.state = {id:sessionId, status};
  function start(tag) {
    const command = [
      `await nct.screen.sendLine('printf ready > /tmp/${tag}-start');`,
      "await nct.sleep(7000);",
      `await nct.screen.sendLine('printf done > /tmp/${tag}-end');`,
    ].join("\n");
    void runAutomationScript({sessionId, initiatedBy:"user",
      sessionMeta:{connected:status === "connected", name:host.label, hostname:host.hostname, username:host.username},
      snippet:{id:tag, label:"script-"+tag, kind:"script", targetsAllHosts:true, command}});
  }
  const focusedSessionId = scope === "here" ? sessionId : scope === "all" ? undefined : "another-session";
  return <>
    <ScriptAutomationRoot/>
    <header>
      <button onClick={() => setSessionId(crypto.randomUUID())}>Connect</button>
      <button onClick={() => setPanelVisible(visible => !visible)}>Toggle panel</button>
      {["here","other","all"].map(key => <button key={key} onClick={() => setScope(key)}>Panel {key}</button>)}
      {["stop","finish","pause"].map(tag => <button key={tag} onClick={() => start(tag)}>Run {tag}</button>)}
    </header>
    {panelVisible && <div data-test="script-panel" style={{position:"fixed",right:0,bottom:0,width:300,height:220,zIndex:9}}>
      <ScriptsSidePanel snippets={empty} packages={empty} onSnippetClick={noop}
        focusedSessionId={focusedSessionId} runs={runs} onPauseRun={pauseScriptRun}
        onResumeRun={resumeScriptRun} onStopRun={stopScriptRun}/>
    </div>}
    {sessionId && <section style={{height:520,width:900}}>
      <Terminal host={host} keys={empty} identities={empty} snippets={empty} sessionId={sessionId}
        isVisible vaultInitializedOverride theme="dark" fontFamilyId="menlo" fontSize={14}
        terminalTheme={TERMINAL_THEMES[0]} terminalSettings={settings} onStatusChange={onStatusChange}/>
    </section>}
  </>;
}
createRoot(document.getElementById("root")).render(
  <I18nProvider locale="en"><TooltipProvider><Fixture/></TooltipProvider></I18nProvider>
);
