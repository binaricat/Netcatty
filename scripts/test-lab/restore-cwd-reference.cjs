// Started by remote-copy-restore-x11.py --reference with an isolated OpenSSH server.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {createRequire} = require("node:module");
const delay = ms => new Promise(resolve=>setTimeout(resolve,ms));

async function run() {
  const source=path.resolve(process.argv[2] || "../netcatty"), load=createRequire(path.join(source,"package.json"));
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-restore-cwd-"));
  try {
    const renderer = process.env.NETCATTY_JUMP_LAB ? "jump-guard-reference.jsx" : (process.env.NETCATTY_ET_LAB || process.env.NETCATTY_MOSH_LAB) ? "mosh-reference.jsx" : process.env.NETCATTY_COLD_LINES ? "cold-lines-reference.jsx" : process.env.NETCATTY_COLD_SSH ? "cold-ssh-reference.jsx"
      : process.env.NETCATTY_MIXED_RESTORE ? "mixed-workspace-restore-reference.jsx" : "restore-cwd-reference.jsx";
    const fixture = fs.readFileSync(path.join(__dirname,"fixtures",renderer),"utf8")
      .replace("__LAB_HOST__",()=>process.env.NETCATTY_CWD_FIXTURE);
    load("esbuild").buildSync({absWorkingDir:source,stdin:{
      contents:fixture,
      resolveDir:source,loader:"jsx"}, jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
      alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
      define:{"process.env.NODE_ENV":'"production"'},loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl"},
      outfile:path.join(dir,"renderer.js")});
    execFileSync(load("electron"),[__filename,source,dir],{stdio:"inherit",timeout:150000,env:{...process.env,TMPDIR:dir}});
  } finally {fs.rmSync(dir,{recursive:true,force:true});}
}

async function exercise() {
  const electron=require("electron"), {app,BrowserWindow,protocol,ipcMain}=electron;
  const [source,dir]=process.argv.slice(2), load=createRequire(path.join(source,"package.json"));
  app.setPath("userData",path.join(dir,"profile"));
  protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
  app.on("window-all-closed",()=>{});
  await app.whenReady();
  protocol.handle("app",request=>new URL(request.url).pathname==="/renderer.js"
    ? new Response(fs.readFileSync(path.join(dir,"renderer.js")),{headers:{"Content-Type":"text/javascript"}})
    : new Response('<!doctype html><div id="root"></div><script type="module" src="renderer.js"></script>',
                   {headers:{"Content-Type":"text/html"}}));
  const {resolvePreloadPath,resolvePreloadWebPreferences}=load("./electron/preloadPath.cjs");
  const preload=resolvePreloadPath(path.join(source,"electron"));
  const sessions=new Map(), dialIds=[];
  const terminal=load("./electron/bridges/terminalBridge.cjs"), ssh=load("./electron/bridges/sshBridge.cjs");
  const deps={sessions,electronModule:electron};
  terminal.init(deps); ssh.init(deps);
  const registered=new Set();
  const registrar={
    handle(name,handler){
      if(registered.has(name)) return;
      registered.add(name);
      ipcMain.handle(name,(event,...args)=>{
        if (process.env.NETCATTY_SSH_SELECTION_LAB && ["netcatty:start", "netcatty:local:start", "netcatty:mosh:start", "netcatty:et:start"].includes(name)) {
          dialIds.push([args[0].sessionId, name]);
        } else if ((process.env.NETCATTY_JUMP_LAB && ["netcatty:start", "netcatty:mosh:start", "netcatty:et:start"].includes(name)) || (process.env.NETCATTY_ET_LAB && name==="netcatty:et:start") || (process.env.NETCATTY_MOSH_LAB && name==="netcatty:mosh:start") || (process.env.NETCATTY_COLD_SSH && name==="netcatty:start") ||
          (process.env.NETCATTY_COLD_LINES && ["netcatty:serial:start","netcatty:telnet:start"].includes(name))) dialIds.push(args[0].sessionId);
        return handler(event,...args);
      });
    },
    on:(...args)=>ipcMain.on(...args)
  };
  terminal.registerHandlers(registrar); ssh.registerHandlers(registrar);
  async function until(label,fn) {
    const deadline=Date.now()+11000;
    while(Date.now()<deadline) {const value=await fn(); if(value) return value; await delay(40);}
    throw Error("Timed out "+label);
  }
  async function makeWindow(query) {
    const win=new BrowserWindow({width:1100,height:700,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
    win.webContents.debugger.attach("1.3");
    win.webContents.on("console-message",e=>{if(e.level==="error") console.error(e.message);});
    await win.loadURL("app://netcatty/index.html?"+query);
    await until("renderer ready",()=>win.webContents.executeJavaScript("Boolean(document.querySelector('button'))"));
    return win;
  }
  async function click(win,expr,button="left") {
    const web=win.webContents, point=await until("visible control "+expr,()=>web.executeJavaScript(
      '(()=>{const e='+expr+'; if(!e)return null;const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()'));
    await web.debugger.sendCommand("Input.dispatchMouseEvent",{type:"mouseMoved",...point});
    for(const type of ["mousePressed","mouseReleased"])
      await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button,clickCount:1,...point});
  }
  try {
    if(process.env.NETCATTY_SSH_SELECTION_LAB) {
      await require("./ssh-transport-selection-reference.cjs")({makeWindow,click,until,dialIds,dir});
      return;
    }
    if(process.env.NETCATTY_JUMP_LAB) { await require("./jump-guard-reference.cjs").test({makeWindow,click,until,dialIds}); return; }
    if(process.env.NETCATTY_ET_LAB) { await require("./et-reference.cjs").test({makeWindow,click,until,dialIds}); return; }
    if(process.env.NETCATTY_MOSH_LAB) {
      await require("./mosh-reference.cjs").test({makeWindow,click,until,dialIds});
      return;
    }
    if(process.env.NETCATTY_COLD_LINES) {
      await require("./cold-lines-reference.cjs").test({makeWindow,click,until,dialIds});
      return;
    }
    if(process.env.NETCATTY_COLD_SSH) {
      await require("./cold-ssh-reference.cjs").test({makeWindow,click,until,dialIds});
      return;
    }
    if(process.env.NETCATTY_MIXED_RESTORE) {
      const {testMixedWorkspace}=require("./mixed-workspace-restore-reference.cjs");
      await testMixedWorkspace({makeWindow,click,until,dir});
      return;
    }
    const host=JSON.parse(process.env.NETCATTY_CWD_FIXTURE);
    const home="/home/nctclone", relative="restore space's case";
    for(const [label, path, removed, fresh, expected] of [
      ["saved-tilde","~/"+relative,false,false,home+"/"+relative],
      ["deleted-absolute","/srv/source work",true,false,"/srv/source work"],
      ["deleted-tilde","~/"+relative,true,false,home+"/"+relative],
      ["duplicate-tilde","~/"+relative,true,true,home],
      ["saved-network","/srv/source work",false,false,home],
    ]) {
      const query=new URLSearchParams({cwd:path});
      if(label==="saved-network") query.set("network","1");
      if(removed) query.set("deleted","1");
      if(fresh) query.set("fresh","1");
      const win=await makeWindow(query.toString());
      const web=win.webContents, read=expr=>web.executeJavaScript(expr);
      const pass=`[...document.querySelectorAll('input[type="password"]')].find(e=>e.getBoundingClientRect().width)`;
      if(removed){
        await click(win,pass);
        await web.debugger.sendCommand("Input.insertText",{text:host.password});
        for(const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      }
      await until("connected "+label,()=>read("window.statusNow === 'connected'"));
      await delay(750);
      const marker="/tmp/netcatty-official-"+label;
      await read('document.querySelector(".xterm-helper-textarea").focus()');
      await web.debugger.sendCommand("Input.insertText",{text:'pwd -P > '+marker});
      for(const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      const actual=await until("shell pwd "+label,()=>execFileSync("docker",["exec",process.env.NETCATTY_CWD_SERVER,
        "sh","-c",'test ! -f "$1" || cat "$1"',"sh",marker],{encoding:"utf8"}).trim());
      console.log("Official",label,actual);
      assert.equal(actual,expected);
      win.destroy();
    }
  } finally {app.quit();}
}
if(process.versions.electron) exercise().then(()=>require("electron").app.exit(0)).catch(e=>{console.error(e);require("electron").app.exit(1);});
else run().catch(e=>{console.error(e);process.exitCode=1;});
