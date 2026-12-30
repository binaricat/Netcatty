import React,{useRef,useState} from "react";
import {createRoot} from "react-dom/client";
import {useSftpState} from "@/application/state/useSftpState";
import {applyDualPaneSftpOpen,dualPaneTabFromPane} from "@/domain/sftpDualPaneOpen";
import {buildCacheKey} from "@/application/state/sftp/sharedRemoteHostCache";
import {I18nProvider} from "@/application/i18n/I18nProvider";

import {useSftpPaneFiles} from "@/components/sftp/hooks/useSftpPaneFiles";
import {SftpFileRow} from "@/components/sftp/SftpFileRow";
import {SftpPaneTreeView} from "@/components/sftp/SftpPaneTreeView";
import {useSftpViewFileOps} from "@/components/sftp/hooks/useSftpViewFileOps";
import {useSftpPaneSorting} from "@/application/state/sftp/useSftpPaneSorting";
import {useI18n} from "@/application/i18n/I18nProvider";
import {TooltipProvider} from "@/components/ui/tooltip";
import {SftpPaneFileList} from "@/components/sftp/SftpPaneFileList";
import {SftpPaneToolbar} from "@/components/sftp/SftpPaneToolbar";
import {useSftpPanePath} from "@/components/sftp/hooks/useSftpPanePath";
import {useSftpPaneDialogs} from "@/components/sftp/hooks/useSftpPaneDialogs";
import {SftpPaneDialogs} from "@/components/sftp/SftpPaneDialogs";
function ErrorList({pane,side,state,t}){
  const sorting=useSftpPaneSorting(),list=useRef(null);
  return <div id="confirmed-folder-error"><SftpPaneFileList t={t} pane={pane} side={side} sorting={sorting}
    isPaneFocused={true} fileListRef={list} sortedDisplayFiles={[]} shouldVirtualize={false} visibleRows={[]}
    rowHeight={32} onRefresh={()=>state.refresh(side)} onClearSelection={()=>{}}/></div>;
}
function PathBar({pane,side,navigate,state,openEntry,errors,physical}){
  const {t}=useI18n(),filter=useRef(null);
  const {sortedDisplayFiles}=useSftpPaneFiles({files:pane.files,connection:pane.connection,filter:"",showHiddenFiles:false,enableListView:true,sortField:"name",sortOrder:"asc",directoriesFirst:true});
  const path=useSftpPanePath({connection:pane.connection,files:pane.files,showHiddenFiles:pane.showHiddenFiles,onNavigateTo:navigate});
  return <section id={side} style={{height:240,width:720}}>
    <SftpPaneToolbar t={t} pane={pane} filterInputRef={filter} onNavigateBack={()=>state.navigateBack(side)} onNavigateForward={()=>state.navigateForward(side)} onNavigateTo={navigate} viewMode="list" bookmarks={[]} {...path}/>
    {errors && side==="right" && pane.error && <ErrorList pane={pane} side={side} state={state} t={t}/>}
    {physical && sortedDisplayFiles.filter(f=>["..","shared.txt"].includes(f.name)).map(f=><div key={f.name} data-file={f.name===".."?"parent":"shared"}><SftpFileRow entry={f} index={0} visibleColumns={{}} columnWidths={{name:420}} onSelect={()=>{}} onOpen={openEntry}/></div>)}
    {errors && pane.files.filter(f=>["locked","proof.txt"].includes(f.name)).map((f,i)=><div key={f.name} data-name={f.name}><SftpFileRow entry={f} index={i} visibleColumns={{}} columnWidths={{name:400}} onSelect={()=>{}} onOpen={openEntry}/></div>)}
  </section>;
}
function Listing({pane,side,onOpen,state,tree}){
  const sorting=useSftpPaneSorting();
  const {sortedDisplayFiles:rows}=useSftpPaneFiles({files:pane.files,connection:pane.connection,
    filter:"",showHiddenFiles:false,enableListView:true,sortField:"name",sortOrder:"asc",directoriesFirst:true});
  if(tree && pane.connection) return <section id={side} data-path={pane.connection.currentPath} style={{height:250}}>
    <SftpPaneTreeView pane={pane} side={side} sorting={sorting} reloadRequest={{token:0}}
      draggedFiles={null} onPrepareSelection={()=>{}} onLoadChildren={async()=>[]}
      onOpenEntry={onOpen} folderDoubleClickBehavior="navigate"
      onNavigateUp={()=>state.navigateUp(side)} onNavigateTo={path=>state.navigateTo(side,path)}/>
  </section>;
  return <section id={side} data-path={pane.connection?.currentPath}>{rows.filter(f=>["formal-dir",".."].includes(f.name)).map((f,i)=><div
    key={f.name} data-row={f.name}><SftpFileRow entry={f} index={i} visibleColumns={{}} columnWidths={{name:400}}
    onSelect={()=>{}} onOpen={onOpen}/></div>)}</section>;
}
function PhysicalDelete({state, t, host}) {
  const pane = state.rightPane;
  const dialogs = useSftpPaneDialogs({t, pane,
    onDeleteFilesAtPath: (...args) => state.deleteFilesAtPath("right", ...args),
    onClearSelection: () => state.clearSelection("right"),
  });
  return <>
    <button id="delete-proof" onClick={() => dialogs.openDeleteConfirm([pane.connection.currentPath + "/delete-only.txt"])}>Delete test file</button>
    <SftpPaneDialogs {...dialogs} hostLabel={host.label} t={t} hosts={[host]} side="right" currentPath={pane.connection?.currentPath}/>
  </>;
}
function Fixture({host:original, newPort, paths, showHidden}) {
  const [host,setHost]=useState(original), first=useRef(null);
  const empty=useRef([]);
  const state=useSftpState([host],empty.current,empty.current,{defaultShowHiddenFiles:showHidden,terminalSettings:{verifyHostKeys:false}});
  const {t}=useI18n(),stateRef=useRef(state);stateRef.current=state;
  const behaviors=useRef("transfer");
  const [tree,setTree]=useState(false);
  const ops=useSftpViewFileOps({sftpRef:stateRef,behaviorRef:behaviors,autoSyncRef:useRef(false),
    getOpenerForFileRef:useRef(()=>paths==="physical"?{openerType:"builtin-editor"}:undefined),t});
  const open=()=>{
    const key=buildCacheKey(host.id,host.hostname,host.port,host.protocol,host.sftpSudo,host.username,host.sftpFileProtocol);
    const tabs=q=>q.tabs.map(tab=>dualPaneTabFromPane(tab,tab.connection?state.getConnectionCacheKey(tab.connection.id):null));
    applyDualPaneSftpOpen({leftTabs:tabs(state.leftTabs),rightTabs:tabs(state.rightTabs),
      selectTab:state.selectTab,connect:(side,h,opts)=>state.connect(side,h==="local"?"local":host,opts)},host,key);
  };
  window.fileNow=()=>({path:ops.textEditorTarget?.fullPath,content:ops.textEditorContent,open:ops.showTextEditor});
  window.statusNow=()=>({right:state.rightPane.connection?.status,rc:state.rightPane.connection?.id,
    rpath:state.rightPane.connection?.currentPath,rloading:state.rightPane.loading,transfers:state.transfers.map(t=>({status:t.status,error:t.error,path:t.targetPath})),rfiles:state.rightPane.files.map(f=>f.name),error:state.rightPane.error,left:state.leftPane.connection?.status,
    lfiles:state.leftPane.files.map(f=>f.name),lpath:state.leftPane.connection?.currentPath});
  return <><button id="edit-port" onClick={()=>{first.current=state.rightTabs.activeTabId;setHost({...host,port:newPort})}}>Change saved port</button>
    <button id="first-tab" onClick={()=>state.selectTab("right",first.current)}>First SFTP tab</button><button id="open" onClick={open}>Open SFTP</button>
    <button id="pref" onClick={()=>{behaviors.current="open";}}>Open preference</button>
    <button id="tree" onClick={()=>setTree(value=>!value)}>Toggle tree</button>
    <button id="refresh" onClick={()=>state.refresh("right")}>Refresh</button>
    <button id="transfer" onClick={()=>state.startTransfer([{name:"probe.txt",isDirectory:false,
      sourceConnectionId:state.leftPane.connection.id,sourcePath:state.leftPane.connection.currentPath}],
      "left","right",{sourceConnectionId:state.leftPane.connection.id,sourcePath:state.leftPane.connection.currentPath})}>Upload</button>
    {paths==="physical" && <PhysicalDelete state={state} t={t} host={host}/>}
    {paths==="physical" && <button id="copy-proof" onClick={() => state.startTransfer([{name:"shared.txt",isDirectory:false}],"right","right", {targetPath:state.rightPane.connection.currentPath.replace(/\/jump\/\.\.$/,"/copy-here")})}>Copy to source fixture</button>}
    {paths==="physical" && ops.showTextEditor && <section><textarea id="remote-draft" value={ops.textEditorContent} onChange={e=>ops.setTextEditorContent(e.target.value)}/><button id="save-file" onClick={()=>ops.handleSaveTextFile(ops.textEditorContent)}>Save</button></section>}
    {paths ? ["left","right"].map(side=><PathBar key={side} side={side} pane={state[side+"Pane"]} state={state} openEntry={side==="right"?ops.onOpenEntryRight:ops.onOpenEntryLeft} errors={paths==="errors"} physical={paths==="physical"} navigate={p=>state.navigateTo(side,p)}/>) : <>
    <Listing side="left" pane={state.leftPane} onOpen={ops.onOpenEntryLeft} state={state} tree={tree}/>
    <Listing side="right" pane={state.rightPane} onOpen={ops.onOpenEntryRight} state={state} tree={tree}/>
    </>}
  </>;
}
window.fixture=(host,newPort,paths,showHidden)=>createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture host={host} newPort={newPort} paths={paths} showHidden={showHidden}/></TooltipProvider></I18nProvider>);
