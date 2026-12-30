const fs=require("node:fs"),os=require("node:os"),path=require("node:path"),{execFileSync}=require("node:child_process");
const {createRequire}=require("node:module"),assert=require("node:assert/strict");
const pause=ms=>new Promise(r=>setTimeout(r,ms));
async function build(){
 const source=path.resolve(process.argv[2]),load=createRequire(path.join(source,"package.json"));
 const renderer=process.argv[3]==="--follow"?"sftp-follow-reference.jsx":process.argv[3].startsWith("--editor-")?"sftp-editor-shortcuts-reference.jsx":"sftp-recovery-reference.jsx";
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-sftp-reopen-"));
 try{
  if(process.argv[3]==="--follow" && process.env.NETCATTY_SFTP_FOLLOW_CASE==="renderer"){
   const {createServer}=await import(load.resolve("vite")),tailwind=(await import(load.resolve("@tailwindcss/vite"))).default;
   const server=await createServer({root:source,configFile:false,plugins:[tailwind()],logLevel:"error",server:{middlewareMode:true},optimizeDeps:{noDiscovery:true}});
   try{fs.writeFileSync(path.join(dir,"app.css"),(await server.transformRequest("/index.css?direct")).code);}finally{await server.close();}
  }
  load("esbuild").buildSync({absWorkingDir:source,stdin:{contents:fs.readFileSync(path.join(__dirname,"fixtures",renderer),"utf8"),
    resolveDir:source,loader:"jsx"},jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
    alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
    define:{"process.env.NODE_ENV":'"production"'},outfile:path.join(dir,"bundle.js")});
  execFileSync(load("electron"),[__filename,source,dir,process.argv[3]],{stdio:"inherit",timeout:70000});
 }finally {fs.rmSync(dir,{recursive:true,force:true});}
}
async function run(){
 const {app,BrowserWindow,protocol,ipcMain}=require("electron"),[source,dir]=process.argv.slice(2);
 const load=createRequire(path.join(source,"package.json"));
 app.disableHardwareAcceleration();
 if(process.argv[4].startsWith("--editor-owner-")) app.on("window-all-closed",()=>{});
 app.setPath("userData",path.join(dir,"profile"));
 const local=path.join(dir,"local");fs.mkdirSync(local);app.setPath("home",local);process.env.HOME=local;
 if(process.argv[4]==="--paths"){
  fs.mkdirSync(path.join(local,".secret-lab"));
  for(let i=0;i<10;i++)fs.mkdirSync(path.join(local,"cap-lab-"+i));
 }
 if(process.argv[4]==="--follow") { const fd=fs.openSync(path.join(local,"upload.bin"),"w");fs.ftruncateSync(fd,128<<20);fs.closeSync(fd); }
 fs.mkdirSync(path.join(local,"formal-dir"));fs.writeFileSync(path.join(local,"formal-dir","child.txt"),"local child\n");
 fs.writeFileSync(path.join(local,"probe.txt"),"real release transfer\n");
 protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
 await app.whenReady();
 const editorCase=process.argv[4].startsWith("--editor-");
 if(editorCase) protocol.handle("app",r=>require("./sftp-editor-shortcuts-reference.cjs").resource(r,dir,source));
 else protocol.handle("app",r=>new URL(r.url).pathname==="/bundle.js"?new Response(fs.readFileSync(path.join(dir,"bundle.js")),{headers:{"Content-Type":"text/javascript"}}):
  new URL(r.url).pathname==="/app.css" ? new Response(fs.readFileSync(path.join(dir,"app.css")),{headers:{"Content-Type":"text/css"}}) :
  new Response('<!doctype html>'+(fs.existsSync(path.join(dir,"app.css"))?'<link rel="stylesheet" href="app.css">':"")+'<div id="root"></div><script type="module" src="bundle.js"></script>',{headers:{"Content-Type":"text/html"}}));
 const electron=require("electron"),deps={sessions:new Map(),sftpClients:new Map(),electronModule:electron};
 const used=new Set(), registrar={handle(name,h){if(!used.has(name)){used.add(name);ipcMain.handle(name,h);}}};
 const sftp=load("./electron/bridges/sftpBridge.cjs"),localfs=load("./electron/bridges/localFsBridge.cjs");
 sftp.init(deps); sftp.registerHandlers(registrar); if(localfs.init)localfs.init(deps);localfs.registerHandlers(registrar);
 if(process.argv[4]==="--follow"){
  registrar.on=(...args)=>ipcMain.on(...args);
  const term=load("./electron/bridges/terminalBridge.cjs"),ssh=load("./electron/bridges/sshBridge.cjs");
  term.init(deps);ssh.init(deps);term.registerHandlers(registrar);ssh.registerHandlers(registrar);
 }
 const transfer=load("./electron/bridges/transferBridge.cjs");transfer.init(deps);transfer.registerHandlers(registrar);
 const p=load("./electron/preloadPath.cjs"); const preload=p.resolvePreloadPath(path.join(source,"electron"));
 const ownerMode=process.argv[4].startsWith("--editor-owner-") && process.argv[4].slice("--editor-owner-".length);
 const manager=load("./electron/bridges/windowManager.cjs");
 const windowOptions={preload,isMac:false,isDev:false,electronDir:path.join(source,"electron"),persistWindowState:false};
 const other=ownerMode && await manager.createWindow(electron,{...windowOptions,registerAsMainWindow:ownerMode==="peer"});
 const win=ownerMode ? await manager.createWindow(electron,{...windowOptions,registerAsMainWindow:ownerMode!=="peer"}) : new BrowserWindow({show:true,width:920,height:650,webPreferences:{preload,...p.resolvePreloadWebPreferences(preload)}});
 const web=win.webContents;web.on("console-message",ev=>{if(ev.level==="error")console.error(ev.message);});
 if(editorCase) require("./sftp-editor-shortcuts-reference.cjs").register(electron,load,source,preload);
 if(ownerMode) {
   ipcMain.handle("netcatty:window:closeEditorTabs",(_e,payload)=>manager.closeEditorWindowTabs(electron,payload));
   ipcMain.on("netcatty:editorWindow:tabsClosed",(_e,payload)=>manager.reportEditorTabsClosed(electron,payload));
   win.setSize(920,650); win.show();
 } else await win.loadURL("app://netcatty/index.html");
 const js=q=>web.executeJavaScript(q),deadline=async(fn)=>{const end=Date.now()+11000;while(Date.now()<end){if(await fn())return;await pause(90);}throw Error("condition timed out "+JSON.stringify(await js("window.statusNow?.()")));};
 await deadline(()=>js("Boolean(window.fixture)"));
 const h={id:"formal-ssh",label:"Formal SSH",hostname:"127.0.0.1",port:Number(process.env.NETCATTY_REFERENCE_SSH_PORT),
  username:"nctclone",password:process.env.NETCATTY_REFERENCE_SSH_PASSWORD,authMethod:"password",protocol:"ssh",tags:[]};
 if(process.argv[4]==="--follow"){
  await js("window.fixture("+JSON.stringify(h)+")");
  const press=async selector=>{const [x,y]=await js("(()=>{const n=document.querySelector("+JSON.stringify(selector)+");if(!n)return [];n.scrollIntoView({block:'nearest',inline:'nearest'});const r=n.getBoundingClientRect(),x=Math.round(r.x+r.width/2),y=Math.round(r.y+r.height/2);return n.contains(document.elementFromPoint(x,y))?[x,y]:[]})()");assert.ok(x&&y,selector);for(const type of ["mouseMove","mouseDown","mouseUp"])web.sendInputEvent({type,x,y,button:"left",clickCount:1});};
  await require("./sftp-follow-reference.cjs")({js,press,deadline,pause,web});return;
 }
 if(ownerMode) await js("window.testOwnerClose="+JSON.stringify(ownerMode));
 if(ownerMode || process.argv[4].startsWith("--editor-closing-")) await js("window.testClosingEditor=true");
 if(process.argv[4]!=="--editor-chords" && editorCase) await js("window.testPendingEditor=true");
 await js("window.fixture("+JSON.stringify(h)+","+Number(process.env.NETCATTY_REFERENCE_PORT_B || 0)+","+JSON.stringify(process.argv[4]==="--navigation-errors"?"errors":process.argv[4]==="--physical-path"?"physical":process.argv[4]==="--paths")+","+(process.env.NETCATTY_SFTP_PATH_HIDDEN==="1")+")");
 const click=async id=>{const [x,y]=await js('(()=>{const r=document.getElementById("'+id+'").getBoundingClientRect();return [Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]})()');
  for(const type of ["mouseMove","mouseDown","mouseUp"])web.sendInputEvent({type,x,y,button:"left",clickCount:1});};
 await deadline(()=>js("Boolean(document.getElementById('open'))"));await click("open");
 await deadline(()=>js("window.statusNow().rfiles.includes('formal-dir')"));
 if(editorCase){
   if(process.argv[4]!=="--editor-chords")
     await require("./sftp-editor-pending-reference.cjs")(win,electron,click,process.argv[4]==="--editor-pending-error",
       process.argv[4].startsWith("--editor-closing-") && process.argv[4].slice("--editor-closing-".length), ownerMode && {mode:ownerMode,other});
   else await require("./sftp-editor-shortcuts-reference.cjs").exercise(win,electron,click);
   return;
 }
 if(["--paths","--navigation-errors","--physical-path"].includes(process.argv[4])){
 const snap=async()=>{const s=await js("window.statusNow()");return {left:s.lpath,right:s.rpath,leftFiles:s.lfiles,rightFiles:s.rfiles};};
 const c=async(selector,count=1)=>{const box=await js('(()=>{const n=document.querySelector('+JSON.stringify(selector)+');if(!n)return []; const r=n.getBoundingClientRect();return [Math.round(r.x+Math.max(2,r.width/2)),Math.round(r.y+r.height/2)];})()');
  assert.equal(box.length,2,selector);const[x,y]=box;for(let i=1;i<=count;i++)for(const type of ["mouseDown","mouseUp"])web.sendInputEvent({type,x,y,button:"left",clickCount:i});};
 const key=(keyCode,modifiers=[])=>{for(const type of ["keyDown","keyUp"])web.sendInputEvent({type,keyCode,modifiers});};
 if(process.argv[4]==="--physical-path"){
   await require("./sftp-physical-path-reference.cjs")({c,js,web,key,deadline,snap,pause});
 } else if(process.argv[4]==="--navigation-errors"){
   await require("./sftp-navigation-failure-reference.cjs")({c,js,web,key,deadline,snap,pause});
 } else for(const side of ["left","right"]){
  const pathsel="#"+side+' [data-section="terminal-sftp-path"]', inp=pathsel+" input",home=(await snap())[side];
  const status=()=>js('(()=>{const input=document.querySelector('+JSON.stringify(inp)+');return input&&{value:input.value,start:input.selectionStart,end:input.selectionEnd,opts:[...input.parentElement.querySelectorAll("button")].map(b=>b.textContent.trim())};})()');
  await pause(350); await c(pathsel,2); await deadline(async()=>{const s=await status();return s && s.end===s.value.length && s.start===0;});
  await web.insertText("cap-lab"); await deadline(async()=> (await status())?.opts.length===8);
  const folders=(await status()).opts; key("Up");key("Tab");
  await deadline(async()=> (await status())?.value===folders.at(-1));
  key("a",["control"]); await deadline(async()=>{const s=await status();return s&&s.start===0&&s.end===s.value.length;}); await web.insertText("secret-lab");
  await deadline(async()=> (await status())?.value==="secret-lab");
  assert.equal((await status()).opts.includes(home+"/.secret-lab"),process.env.NETCATTY_SFTP_PATH_HIDDEN==="1");
  key("a",["control"]); await deadline(async()=>{const s=await status();return s&&s.start===0&&s.end===s.value.length;});
  await web.insertText("FORMAL"); await deadline(async()=>{const s=await status();return s?.value==="FORMAL" && s.opts.includes(home+"/formal-dir");});
  key("Down");key("Tab");await deadline(async()=> (await status())?.value===home+"/formal-dir");
  key("Return");await deadline(async()=> (await snap())[side+"Files"].includes("child.txt"));
  console.log(side,"double-click selected the full path; typing replaced it; Down + Tab completed visible folder; Enter navigated to", (await snap())[side]);
  await pause(350); await c(pathsel,2);await deadline(async()=> (await status())?.value===(await snap())[side]);
  await web.insertText("/tm"); await deadline(async()=> (await status())?.opts.includes("/tmp"));key("Down");key("Return");
  await deadline(async()=> (await snap())[side]==="/tmp"); console.log(side,"quick path /tmp selected via Down + Enter");
  await pause(350); await c(pathsel,2); await deadline(async()=> {const s=await status();return s&&s.start===0&&s.end===s.value.length;});
  await web.insertText("/not-a-real-path"); await deadline(async()=> (await status())?.value==="/not-a-real-path"); key("Escape");
  await deadline(async()=> !(await status())); assert.equal((await snap())[side],"/tmp");
  await pause(350); await c(pathsel,2); await deadline(async()=> {const s=await status();return s&&s.start===0&&s.end===s.value.length;});
  await web.insertText("   "+home+"   "); await deadline(async()=> (await status())?.value==="   "+home+"   "); await c("#pref");
  await deadline(async()=> !(await status()) && (await snap())[side]===home);
  await pause(350); await c(pathsel,2); await deadline(async()=> {const s=await status();return s&&s.start===0&&s.end===s.value.length;});
  await web.insertText("formal"); await deadline(async()=> (await status())?.opts.includes(home+"/formal-dir"));
  await c(pathsel+" button"); await deadline(async()=> (await snap())[side+"Files"].includes("child.txt"));
  console.log(side,"Escape kept directory, blur submitted trimmed path and mouse chose a candidate");
 }
 } else if(process.argv[4] === "--changed-port"){
  const first=await js("window.statusNow().rc");
  await click("edit-port");await pause(100);await click("open");
  await deadline(()=>js("window.statusNow().rfiles.includes('new-endpoint.txt')"));
  assert.notEqual(await js("window.statusNow().rc"),first);
  await click("first-tab");await deadline(()=>js("window.statusNow().rfiles.includes('formal-dir')"));
  assert.equal(await js("window.statusNow().rc"),first);
  for(const server of [process.env.NETCATTY_REFERENCE_CONTAINER,process.env.NETCATTY_REFERENCE_CONTAINER_B]){
   const log=execFileSync("docker",["exec",server,"cat","/tmp/remote-copy-sshd.log"],{encoding:"utf8"});
   assert.equal(log.split("\n").filter(line=>line.includes("subsystem 'sftp'")).length,1);
  }
  console.log("Changed endpoint on the same host ID, kept the original view and verified both servers.");
 } else if(process.argv[4] === "--parents"){
 const pathFor=side=>js('document.getElementById('+JSON.stringify(side)+').dataset.path');
 const treeSelector=(side,name)=>`#${side} [data-section="terminal-sftp-tree-row"][data-entry-name=${JSON.stringify(name)}]`;
 const parentCount=side=>js('document.querySelectorAll('+JSON.stringify(`#${side} [data-row=".."], ${treeSelector(side,"..")}`)+').length');
 const rowClick=async(selector,counts,modifiers=[])=>{
  const hit=await js('(()=>{const n=document.querySelector('+JSON.stringify(selector)+');if(!n)return null;const r=n.getBoundingClientRect();const x=Math.round(r.left+Math.min(80,r.width/2)),y=Math.round(r.top+r.height/2);const target=document.elementFromPoint(x,y);return {x,y,inside:!!target&&n.contains(target),tag:target?.outerHTML.slice(0,140)}})()');
  assert(hit,'missing '+selector);
  assert(hit.inside,`${selector} is covered at ${hit.x},${hit.y} by ${hit.tag}`);
  const {x,y}=hit;for(const clickCount of counts) for(const type of ["mouseDown","mouseUp"])web.sendInputEvent({type,x,y,button:"left",clickCount,modifiers});
 };
 const enter=async(side,name,target,tree=false)=>{
  const selector=tree ? treeSelector(side,name) : `#${side} [data-row=${JSON.stringify(name)}] [data-section]`;
  await rowClick(selector,[1,2]);
  await deadline(async()=>await pathFor(side)===target);
 };
 for(const pref of ["transfer","open"]){
  if(pref==="open") await click("pref");
  for(const side of ["left","right"]){
   const home=side==="left"?local:"/home/nctclone";
   await deadline(async()=>await pathFor(side)===home && await parentCount(side)===1);
   await enter(side,"formal-dir",home+"/formal-dir");
   assert.equal(await parentCount(side),1);
   await enter(side,"..",home);
   console.log(side,pref,"visible parent double-click returned to",home);
  }
 }
 await click("tree");
 for(const side of ["left","right"]){
  const home=side==="left"?local:"/home/nctclone";
  await deadline(()=>js('Boolean(document.querySelector('+JSON.stringify(treeSelector(side,"formal-dir"))+'))'));
  await enter(side,"formal-dir",home+"/formal-dir",true);
  const selected=name=>js('document.querySelector('+JSON.stringify(treeSelector(side,name))+')?.dataset.selected');
  await deadline(async()=>await selected("child.txt")==="false");
  await rowClick(treeSelector(side,"child.txt"),[1]);
  await deadline(async()=>await selected("child.txt")==="true");
  await rowClick(treeSelector(side,".."),[1],["control"]);
  await pause(150);
  assert.equal(await selected("child.txt"),"true");
  assert.equal(await selected(".."),"false");
  console.log(side,"Ctrl-click parent preserves child selection");
  await rowClick(treeSelector(side,".."),[1]);
  await deadline(async()=>await selected("child.txt")==="false" && await selected("..")==="false");
  for(const type of ["keyDown","keyUp"])web.sendInputEvent({type,keyCode:"Return"});
  await pause(120);
  assert.equal(await pathFor(side),home+"/formal-dir");
  for(let here=home+"/formal-dir";here!==path.dirname(here);here=path.dirname(here))await enter(side,"..",path.dirname(here),true);
  await deadline(async()=>await parentCount(side)===0);
  console.log(side,"Tree excludes parent from selection, double-click navigates to root");
 }
 await click("tree");
 for(const side of ["left","right"]) await deadline(async()=>await parentCount(side)===0);
 assert.deepEqual((await js("window.statusNow()")).transfers,[]);
 await deadline(()=>js("window.statusNow().rfiles.includes('etc')"));
 } else {
 const docker=(...args)=>execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,...args],{encoding:"utf8"}).trim();
 const channels=()=>docker("cat","/tmp/remote-copy-sshd.log").split("\n").filter(s=>s.includes("subsystem 'sftp'"));
 const snap=async label=>console.log(label,JSON.stringify(await js("window.statusNow()")),channels().length,"subsystems");
 await snap("Initial");
 const worker=docker("ps","-eo","pid=,comm=").split("\n").map(l=>l.trim().split(/\s+/)).find(v=>v[1]==="sftp-server");assert(worker);
 docker("kill","-TERM",worker[0]);await pause(700);
 const priorId=await js("window.statusNow().rc");
 await click("open");await pause(800);await snap("Vault reopen");
 assert.equal(await js("window.statusNow().rc"),priorId);
 assert.equal(channels().length,1);
 // The left pane provides the path actually selected by the release.
 const lpath=await js("window.statusNow().lpath");assert(lpath.startsWith(dir));fs.writeFileSync(path.join(lpath,"probe.txt"),"real release transfer\n");
 await click("transfer");
 await deadline(()=>js("window.statusNow().transfers.some(t=>t.status==='completed')"));
 await snap("Upload after drop");
 assert.equal(docker("cat","/home/nctclone/probe.txt"),"real release transfer");
 assert(channels().length>1);
 console.log("Transferred all 22 bytes after subsystem loss.");
 await click("refresh");await pause(2200);await snap("Refresh after drop");
 }
 win.destroy();
}
if(process.versions.electron)run().then(()=>require("electron").app.exit(0),e=>{console.error(e);require("electron").app.exit(1);});else build().catch(e=>{console.error(e.message);process.exitCode=1;});
