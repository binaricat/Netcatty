import React from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider, useI18n } from "@/application/i18n/I18nProvider";
import GroupDetailsPanel from "@/components/GroupDetailsPanel";
import HostDetailsPanel from "@/components/HostDetailsPanel";
import { SelectHostDialog } from "@/components/SelectHostDialog";
import { ThemeSidePanel } from "@/components/terminal/ThemeSidePanel";
import QuickConnectWizard from "@/components/QuickConnectWizard";
import { QuickSwitcher } from "@/components/QuickSwitcher";
import { ScriptsSidePanel } from "@/components/ScriptsSidePanel";
import { EditorTopTab, SessionTopTab, WorkspaceTopTab } from "@/components/top-tabs/TopTabItems";
import { TooltipProvider } from "@/components/ui/tooltip";

import { DEFAULT_TERMINAL_SETTINGS_SNAPSHOT, publishTerminalSettingsSnapshot } from "@/application/state/terminalSettingsStore";
import { DEFAULT_KEY_BINDINGS } from "@/domain/models/keyBindings";
import { resolveKeyBindings } from "@/domain/customKeyBindings";

window.setMenuBindings = (hotkeyScheme, custom) => publishTerminalSettingsSnapshot({
  ...DEFAULT_TERMINAL_SETTINGS_SNAPSHOT, hotkeyScheme,
  keyBindings: resolveKeyBindings(DEFAULT_KEY_BINDINGS, custom),
});

const root = createRoot(document.getElementById("root"));
const noop = () => {};
const hosts = ["local", "ssh"].map(protocol => ({
  id: "saved-" + protocol, label: "saved-" + protocol, protocol,
  hostname: "localhost", username: "", os: "linux", tags: [],
}));

function BindingMenuTabs({ detached }) {
  const { t } = useI18n();
  const session = {id: "session", hostId: "saved-local", hostname: "localhost", label: "Session", status: "connected", protocol: "local"};
  const workspace = {id: "workspace", title: "Workspace", root: {type: "pane", id: "leaf", sessionId: "pane"}};
  return <div style={{display:"flex"}}>
    <WorkspaceTopTab workspace={workspace} workspaceSessionIds={["pane"]} workspaceSessions={[]}
      paneCount={1} shiftStyle={{}} t={t} onRenameWorkspace={noop} onCopyWorkspace={noop}
      onCloseWorkspace={noop} renderBulkCloseItems={noop} onRequestAddToWorkspace={noop} />
    <SessionTopTab session={session} host={hosts[0]} shiftStyle={{}} t={t}
      onCloseSession={noop} onCopySession={noop} renderBulkCloseItems={noop} />
    <EditorTopTab tabId="editor" editorTab={{id:"file", hostId:"saved-local", fileName:"fixture.txt",
      remotePath:"/fixture.txt", placement:detached ? "window" : "tab"}} shiftStyle={{}} onRequestCloseEditorTab={noop} />
  </div>;
}

function Switcher() {
  const [open,setOpen] = React.useState(true);
  return <QuickSwitcher isOpen={open} query="saved" results={hosts} sessions={[]} workspaces={[]}
    onQueryChange={noop} onSelect={host => window.results.push("connect " + host.id)}
    onEditHost={host => window.results.push("edit " + host.id)} onSelectTab={noop}
    onClose={() => setOpen(false)} showSftpTab={false} />;
}

function Fixture({ kind, inherited }) {
  if (kind === "binding-menus") return <BindingMenuTabs detached={inherited} />;
  if (kind === "tabs") {
    return ["temporary", ...hosts.map(host => host.id)].map(id => {
      const host = hosts.find(entry => entry.id === id);
      const session = { id, hostId: id, label: id, hostname: "localhost",
        status: "connected", protocol: host?.protocol ?? "local" };
      return <SessionTopTab key={id} session={session} host={host} shiftStyle={{}}
        t={key => key} onCopySession={noop} onCloseSession={noop} onRenameSession={noop}
        onEditHost={target => window.results.push(target.id)} renderBulkCloseItems={noop} />;
    });
  }
  if (kind === "switcher") return <Switcher />;
  if (kind === "scripts" || kind === "scripts-bottom") {
    const snippets = [
      { id: "cmd", label: "Window command", command: "echo window-command" },
      { id: "js", label: "Window script", command: "await terminal.sendLine(42)", kind: "script", language: "javascript" },
    ];
    const top = kind === "scripts-bottom" ? "calc(100vh - 160px)" : 90;
    return <div style={{ position: "fixed", right: 4, top, width: 420, height: 600 }}>
      <ScriptsSidePanel snippets={snippets} packages={[]} onSnippetClick={noop}
        onRunScriptOnWorkspace={noop} onSnippetsChange={noop} />
    </div>;
  }
  if (kind === "picker-tab-order") {
    return <SelectHostDialog open hosts={[{ ...hosts[1], tags: ["Work"] }]} selectedHostIds={[]}
      onOpenChange={noop} onConfirm={noop} onSelect={host => window.results.push(host.id)} />;
  }
  if (kind === "weight-tab-order") {
    return <div style={{ width: 360, height: 780 }}><ThemeSidePanel currentThemeId="default" globalThemeId="default"
      currentFontFamilyId="monospace" globalFontFamilyId="monospace" currentFontSize={14} currentFontWeight={400}
      onThemeChange={noop} onFontFamilyChange={noop} onFontSizeChange={noop}
      onFontWeightChange={weight => window.results.push(weight)} /></div>;
  }
  if (kind === "quick-connect" || kind === "quick-connect-keyboard") {
    const identities = kind === "quick-connect-keyboard"
      ? [{id:"spare", label:"Spare identity", username:"spare", authMethod:"password", created:1}]
      : [];
    return <QuickConnectWizard open keys={[]} identities={identities}
      target={{ protocol: "ssh", hostname: "127.0.0.1", username: "tester" }}
      onClose={noop} onConnect={host => window.results.push(host)} />;
  }
  const defaults = inherited ? { vncConfig: { port: 5914 } } : {};
  const panel = { availableKeys: [], identities: [], groups: ["Lab", "Lab/Child"],
    allHosts: hosts, terminalThemeId: "default", terminalFontSize: 14, onCancel: noop,
    onSave: result => window.results.push(result) };
  if (kind === "group") {
    return <GroupDetailsPanel {...panel} groupPath="Lab/Child"
      config={{ path: "Lab/Child", vncConfig: { port: 5907 } }}
      groupConfigs={inherited ? [{ path: "Lab", ...defaults }] : []} />;
  }
  const standalone = kind === "standalone";
  const host = { ...hosts[1], group: "Lab", username: "agent",
    protocol: standalone ? "vnc" : "ssh", port: standalone ? 5907 : 22,
    vncConfig: { enabled: true, port: 5907 } };
  return <HostDetailsPanel {...panel} initialData={host} groupDefaults={defaults} />;
}

let sequence = 0;
window.mountFixture = (kind, inherited) => {
  window.results = [];
  root.render(<I18nProvider locale="en"><TooltipProvider>
    <Fixture key={++sequence} kind={kind} inherited={inherited} />
  </TooltipProvider></I18nProvider>);
};
