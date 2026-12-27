import React, { useEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider, useI18n } from "@/application/i18n/I18nProvider";
import { useSftpState } from "@/application/state/useSftpState";
import { registerEditorSftpWriterScoped } from "@/application/state/editorSftpBridge";
import { useEditorTabs } from "@/application/state/editorTabStore";
import { subscribeEditorWindowDirtyCheck, installEditorWindowSourceListeners, popOutEditorTab } from "@/application/state/editorWindowClient";
import { useSftpViewTabs } from "@/components/sftp/hooks/useSftpViewTabs";
import { useSftpViewFileOps } from "@/components/sftp/hooks/useSftpViewFileOps";
import { EditorTopTab } from "@/components/top-tabs/TopTabItems";
import TextEditorModal from "@/components/TextEditorModal";
import { TextEditorTabView } from "@/components/editor/TextEditorTabView";
import EditorWindowPage from "@/components/editor/EditorWindowPage";
import { TooltipProvider } from "@/components/ui/tooltip";

function Fixture({ host }) {
  const { t } = useI18n(),
    tabs = useEditorTabs();
  const empty = useRef([]);
  const state = useSftpState([host], empty.current, empty.current, {
    terminalSettings: { verifyHostKeys: false },
  });
  const sftpRef = useRef(state);
  sftpRef.current = state;
  const ops = useSftpViewFileOps({
    sftpRef,
    behaviorRef: useRef("open"),
    autoSyncRef: useRef(false),
    getOpenerForFileRef: useRef(() => {}),
    t,
  });
  useEffect(
    () => registerEditorSftpWriterScoped((...args) => sftpRef.current.writeTextFileByConnection(...args)),
    [],
  );
  useEffect(() => installEditorWindowSourceListeners(), []);
  const tabControls = useSftpViewTabs({ sftp: state, sftpRef, hosts: [host] });
  useEffect(() => window.testOwnerClose
    ? subscribeEditorWindowDirtyCheck(() => tabs.some(tab=>tab.placement==="tab" && tab.content !== tab.baselineContent))
    : undefined, [tabs]);
  const target = ops.textEditorTarget;
  const files = state.rightPane.files;
  window.statusNow = () => ({ rfiles: files.map((file) => file.name), active: state.rightPane.id,
    ids: state.rightTabs.tabs.map(tab=>tab.id) });
  return (
    <>
      <button id="open" onClick={() => state.connect("right", host)}>
        Open SFTP
      </button>
      <button
        id="edit-file"
        onClick={() => ops.onEditFileRight(files.find((file) => file.name === "proof.txt"))}
      >
        Edit remote file
      </button>
      {window.testOwnerClose && <>
        <button id="add-owner" onClick={async()=>{await state.connect("right",host,{forceNewTab:true}); window.ownerConnected = true;}}>Open second SFTP connection</button>
        <button id="choose-owner" onClick={()=>state.selectTab("right",window.testFirstSftpId)}>Select first SFTP tab</button>
        <button id="close-owner" onClick={()=>tabControls.handleCloseTabRight(state.rightPane.id)}>Close this SFTP tab</button>
      </>}
      {window.testClosingEditor && <button id="edit-two"
        onClick={() => ops.onEditFileRight(files.find(file => file.name === "aaa-second.txt"))}>Edit second document</button>}
      {ops.showTextEditor && (
        <TextEditorModal
          open
          onClose={() => ops.setShowTextEditor(false)}
          fileName={target.file.name}
          filePath={target.fullPath}
          initialContent={ops.textEditorContent}
          onSave={ops.handleSaveTextFile}
          editorWordWrap={false}
          onToggleWordWrap={() => {}}
          hotkeyScheme="pc"
          keyBindings={[]}
          onPromoteToTab={ops.onPromoteToTab}
          onPopOut={window.testPendingEditor ? ops.onPopOut : undefined}
        />
      )}
      {window.testPendingEditor && <>
        <style>{`
          [data-tab-type=editor]{display:none}
          body.test-show-tab [data-tab-type=editor]{display:flex;position:fixed;right:8px;top:80px;width:160px;height:32px;z-index:2147483000;background:white}
          #netcatty-context-menu-root .pointer-events-auto{pointer-events:auto}
        `}</style>
        {tabs.map(tab => <EditorTopTab key={tab.id} tabId={"editor-" + tab.id} editorTab={tab} host={host}
          suffix="" onRequestCloseEditorTab={() => {}} onPopOutEditorTab={id => popOutEditorTab(id, host.label)} />)}
      </>}
      {tabs
        .filter((tab) => tab.placement === "tab")
        .map((tab) => (
          <TextEditorTabView
            key={tab.id}
            tabId={tab.id}
            hotkeyScheme="pc"
            keyBindings={[]}
            hostById={new Map([[host.id, host]])}
            onRequestClose={() => {}}
            onPopOut={(id) => popOutEditorTab(id)}
          />
        ))}
    </>
  );
}
const mount = (page) =>
  createRoot(document.getElementById("root")).render(
    <I18nProvider locale="en">
      <TooltipProvider>{page}</TooltipProvider>
    </I18nProvider>,
  );
if (location.hash === "#/editor-window")
  mount(<EditorWindowPage settings={{ hotkeyScheme: "pc", keyBindings: [] }} />);
else window.fixture = (host) => mount(<Fixture host={host} />);
