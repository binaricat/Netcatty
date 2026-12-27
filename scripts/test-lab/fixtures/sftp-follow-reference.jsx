import React,{useState,useRef,useCallback,useEffect} from "react";
import {Terminal} from "@xterm/xterm";
import {createRoot} from "react-dom/client";
import {useSftpState} from "@/application/state/useSftpState";
import {useSftpViewFileOps} from "@/components/sftp/hooks/useSftpViewFileOps";
import {useSftpFollowTerminalCwd} from "@/application/state/sftp/useSftpFollowTerminalCwd";
import {shouldProbeCommandCwd,canScheduleCommandCwdProbe} from "@/components/terminalLayer/commandCwdProbe";
import {createTerminalCwdTracker,resolvePreferredTerminalCwd,scheduleBackendCwdProbeAfterCommand} from "@/components/terminal/sftpCwd";
import {netcattyBridge} from "@/infrastructure/services/netcattyBridge";
import {SftpPaneToolbar} from "@/components/sftp/SftpPaneToolbar";
import {TooltipProvider} from "@/components/ui/tooltip";
import {I18nProvider,useI18n} from "@/application/i18n/I18nProvider";
import {useSftpPanePath} from "@/components/sftp/hooks/useSftpPanePath";
function Fixture({host}){
 const bridge=netcattyBridge.get(), id="follow-shell",empty=useRef([]),hosts=useRef([host]);
 const state=useSftpState(hosts.current,empty.current,empty.current,{terminalSettings:{verifyHostKeys:false}}), pane=state.leftPane;
 const sr=useRef(state);sr.current=state;
 const [follow,setFollow]=useState(false),[live,setLive]=useState(null);
 const ops=useSftpViewFileOps({sftpRef:sr,behaviorRef:useRef("open"),autoSyncRef:useRef(false),getOpenerForFileRef:useRef(()=>({openerType:"builtin-editor"})),t:useI18n().t});
 const osc=useRef(0),generation=useRef(0),timer=useRef(null),post=useRef([]);
 const tracker=useRef(createTerminalCwdTracker());
 const submit=(cmd)=>{
  const start=performance.now(),g=++generation.current;
  tracker.current.markRendererCwdStale();setLive(null);timer.current?.();bridge.writeToSession(id,cmd+"\r");
  if(!canScheduleCommandCwdProbe({id,status:"connected",protocol:"ssh"})||!shouldProbeCommandCwd({restoreTerminalCwd:false,visibleSftpHost:{...host,sftpFollowTerminalCwd:follow},sessionHost:host,globalSftpFollowTerminalCwd:false}))return;
  timer.current=scheduleBackendCwdProbeAfterCommand({sessionId:id,osc7SignalAtCommand:osc.current,getOsc7Signal:()=>osc.current,
   getSessionPwd:async (sid,opts)=>{const entry={elapsed:performance.now()-start,opts};post.current.push(entry);const result=await bridge.getSessionPwd(sid,opts);entry.cwd=result?.cwd;return result;},
   canProbe:()=>true,onProbedCwd:cwd=>{if(g===generation.current){tracker.current.setRendererCwd(cwd,"backend-strict");setLive(cwd);}}});
 };
 useEffect(()=>{
   const term=new Terminal({allowProposedApi:true});
   const handler=term.parser.registerOscHandler(7,data=>{
    if(data.startsWith("file://")){
     const path=decodeURIComponent(new URL(data).pathname);
     osc.current++;tracker.current.setRendererCwd(path,"osc7");setLive(path);
    }
    return true;
   });
   const off=bridge.onSessionData(id,event=>term.write(typeof event==="string" ? event : new Uint8Array(event)));
   return ()=>{off();handler.dispose();term.dispose();};
 },[]);
 const calls=useRef([]),t=useI18n().t;
 const read=useCallback(async opts=>{
  let usedBackend=false;
  const result=await resolvePreferredTerminalCwd({sessionId:id,rendererCwd:tracker.current.getRendererCwd(),
   rendererCwdSource:tracker.current.getRendererCwdSource(),getSessionPwd:(sid,o)=>{usedBackend=true;return bridge.getSessionPwd(sid,o)},...opts});
  calls.current.push({opts,result,usedBackend});return result;},[]);
 const policy=useSftpFollowTerminalCwd({activeSessionId:id,focusedSessionId:id,activeTerminalCwd:live,activeTerminalCwdTrusted:!!live,
  canFollowTerminalCwd:true,connectionId:pane.connection?.id,connectionPath:pane.connection?.currentPath,connectionStatus:pane.connection?.status,
  connectionLoading:pane.loading,effectiveFollowTerminalCwd:follow,followTerminalCwdHost:host,hasActiveWork:ops.showTextEditor || !!ops.permissionsState || ops.showFileOpenerDialog || !!state.activeExternalEditCount,
  isVisible:true,ownerPanelOpen:true,onGetTerminalCwd:read,onPendingFollowOverride:()=>{},onSftpFollowTerminalCwdChange:setFollow,sftpRef:sr});
 const nav=p=>state.navigateTo("left",p),path=useSftpPanePath({connection:pane.connection,files:pane.files,showHiddenFiles:false,onNavigateTo:nav});
 const edit=useRef(null);
 const cwd=()=>pane.connection?.currentPath;
 window.statusNow=()=>({cwd:cwd(),files:pane.files.map(f=>f.name),calls:calls.current,follow,busy:ops.showTextEditor,draft:ops.textEditorContent,live,post:post.current,transfers:state.transfers.map(t=>t.status)});
 return <><button id="connect" onClick={async()=>{await bridge.startSSHSession({...host,sessionId:id,cols:80,rows:24,verifyHostKeys:false});await state.connect("left",host,{});await state.connect("right","local")}}>Connect</button>
  <button id="pause-shell" onClick={()=>bridge.writeToSession(id,"touch /tmp/foreground-started; sleep 9; touch /tmp/foreground-done\r")}>Run foreground job</button>
  <button id="cd-a" onClick={()=>bridge.writeToSession(id,"cd ~/shell-a && pwd -P > /tmp/follow-cur\r")}>Shell A</button>
  <button id="no-marker-a" onClick={()=>submit("cd ~/shell-a && pwd -P > /tmp/follow-cur")}>Plain cd A</button>
  <button id="no-marker-b" onClick={()=>submit("cd ~/shell-b && pwd -P > /tmp/follow-cur")}>Plain cd B</button>
  <button id="with-marker-a" onClick={()=>submit("cd ~/shell-a && printf '\\033]7;file://localhost%s\\007' \"$PWD\" && pwd -P > /tmp/follow-cur")}>OSC cd A</button>
  <button id="signal-other" onClick={()=>bridge.writeToSession(id,"printf '\\033]7;file://localhost/home/nctclone/shell-a\\007'\r")}>Report newer prompt</button>
  <button id="cd-b" onClick={()=>bridge.writeToSession(id,"cd ~/shell-b && pwd -P > /tmp/follow-cur\r")}>Shell B</button>
  <button id="manual" onClick={()=>nav("/home/nctclone/manual")}>Browse manually</button>
  <button id="busy" onClick={()=>ops.onOpenEntryLeft(pane.files.find(f=>f.name==="draft.txt"))}>Edit file</button>
  {ops.showTextEditor && <><textarea id="draft" value={ops.textEditorContent} onChange={e=>ops.setTextEditorContent(e.target.value)}/><button id="save" onClick={async()=>{await ops.handleSaveTextFile(ops.textEditorContent);ops.setShowTextEditor(false)}}>Save and close</button></>}
  <button id="upload" onClick={()=>state.startTransfer([{name:"upload.bin",isDirectory:false}],"right","left")}>Upload</button>
  <button id="live" onClick={()=>bridge.writeToSession(id,"printf '\\033]7;file://localhost%s\\007' \"$PWD\"\r")}>Report shell directory</button>
  <div id="toolbar-width" style={{width:820}}><SftpPaneToolbar t={t} pane={pane} filterInputRef={edit} onNavigateBack={()=>{}} onNavigateForward={()=>{}}
   onNavigateTo={nav} viewMode="list" bookmarks={[]} {...path} onGoToTerminalCwd={policy.handleGoToTerminalCwd}
   followTerminalCwd={follow} onToggleFollowTerminalCwd={policy.handleToggleFollowTerminalCwd}/></div></>;
}
window.fixture=h=>createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><Fixture host={h}/></TooltipProvider></I18nProvider>);
