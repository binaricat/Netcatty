// Linux saved-local reconnect and clone reference using the original Terminal and real PTYs.
// Usage: xvfb-run -a node scripts/test-lab/local-reconnect-reference.cjs /path/to/Netcatty
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {createRequire} = require("node:module");
const {execFileSync} = require("node:child_process");

const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

async function run() {
  const source = path.resolve(process.argv[2] || "../netcatty");
  const load = createRequire(path.join(source,"package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-local-reconnect-"));
  try {
    const mode = process.argv[3];
    if (mode && !["--screen-export","--prompt-on", "--prompt-off","--parts-local","--parts-ssh","--script-runs","--script-banner"].includes(mode)) throw Error("Unknown reference mode "+mode);
    const splitRemote = ["--parts-ssh","--script-runs","--script-banner"].includes(mode) ? JSON.parse(fs.readFileSync(process.env.NETCATTY_PROMPT_SSH, "utf8")) : null;
    if(mode?.startsWith("--parts-")) fs.copyFileSync(path.join(__dirname,"fixtures/prompt-parts.bash"),path.join(dir,"prompt-parts.bash"));
    const fixture = fs.readFileSync(path.join(__dirname,"fixtures",mode === "--screen-export" ? "screen-export.jsx" : mode === "--script-banner" ? "script-banner-reference.jsx" : mode === "--script-runs" ? "script-run-reference.jsx" : "local-reconnect-reference.jsx"),"utf8");
    load("esbuild").buildSync({absWorkingDir:source,stdin:{contents:fixture,resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
      alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
      define:{__SPLIT_REMOTE__:JSON.stringify(splitRemote ? {id:"split-ssh",label:"Split SSH",protocol:"ssh",hostname:"127.0.0.1",username:"cwdtest",authMethod:"password",port:splitRemote.port,password:splitRemote.password,tags:[],os:"linux"} : null),__FORCE_PROMPT__:mode ? JSON.stringify(mode !== "--prompt-off") : "null",__LAB_DIR__:JSON.stringify(dir),"process.env.NODE_ENV":'"production"'},
      loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl"},outfile:path.join(dir,"renderer.js")});
    if (mode === "--script-banner" || mode === "--screen-export") {
      const {createServer} = await import(load.resolve("vite"));
      const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
      const vite = await createServer({root:source,configFile:false,plugins:[tailwind()],logLevel:"error",
        server:{middlewareMode:true},optimizeDeps:{noDiscovery:true}});
      try { fs.writeFileSync(path.join(dir,"app.css"), (await vite.transformRequest("/index.css?direct")).code); }
      finally { await vite.close(); }
    }
    fs.mkdirSync(path.join(dir,"child"));
    const css = (mode === "--script-banner" || mode === "--screen-export") ? '<link rel="stylesheet" href="app.css">' : "";
    fs.writeFileSync(path.join(dir,"index.html"),'<!doctype html>'+css+'<div id="root"></div><script type="module" src="renderer.js"></script>');
    execFileSync(load("electron"),[__filename,source,dir,...process.argv.slice(3)],{stdio:"inherit",timeout:90000,
      env:{...process.env,TMPDIR:dir}});
  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
}

async function exercise() {
  const {app,BrowserWindow,ipcMain,protocol} = require("electron");
  protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
  const [source,dir] = process.argv.slice(2);
  app.setPath("userData",path.join(dir,"profile"));
  await app.whenReady();
  protocol.handle("app", request => {
    const pathname = new URL(request.url).pathname;
    if (pathname === "/app.css" && fs.existsSync(path.join(dir,"app.css"))) return new Response(fs.readFileSync(path.join(dir,"app.css")),{headers:{"Content-Type":"text/css"}});
    if (pathname === "/index.html") return new Response(fs.readFileSync(path.join(dir,"index.html")),{headers:{"Content-Type":"text/html"}});
    if (pathname === "/renderer.js") return new Response(fs.readFileSync(path.join(dir,"renderer.js")),{headers:{"Content-Type":"text/javascript"}});
    return new Response(null,{status:404});
  });
  const load = createRequire(path.join(source,"package.json"));
  const {resolvePreloadPath,resolvePreloadWebPreferences} = load("./electron/preloadPath.cjs");
  const preload = resolvePreloadPath(path.join(source,"electron"));
  const win = new BrowserWindow({width:1000,height:760,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
  const web = win.webContents, bridge = load("./electron/bridges/terminalBridge.cjs");
  const exportsSeen=[], exportResults=[];
  if(process.argv[4]==="--screen-export"){
    const logs=load("./electron/bridges/sessionLogsBridge.cjs");
    ipcMain.handle("netcatty:sessionLogs:export", async (event,request)=>{
      exportsSeen.push(request);const result=await logs.exportSessionLog(event,request);exportResults.push(result);return result;
    });
  }
  const sessions = new Map(), requests = [], owners = new Map();
  let peer, beforeStart;
  bridge.init({sessions,electronModule:require("electron")});
  app.on("before-quit",() => bridge.cleanupAllSessions());
  const channels = new Set();
  // Observe the unmodified preload payloads before forwarding to the production IPC handlers.
  bridge.registerHandlers({
    handle(channel,handler) {channels.add(channel); ipcMain.handle(channel,async (event,...args) => {
      if (channel === "netcatty:local:start") {
        requests.push(args[0]);
        owners.set(args[0].sessionId,event.sender);
        if (beforeStart) await beforeStart;
      }
      return handler(event,...args);
    });},
    on(channel,handler) {ipcMain.on(channel,(event,...args) => {
      return handler(event,...args);
    });}
  });
  const splitRemote = ["--parts-ssh","--script-runs","--script-banner"].includes(process.argv[4]) ? JSON.parse(fs.readFileSync(process.env.NETCATTY_PROMPT_SSH, "utf8")) : null;
  if(splitRemote) {
    const ssh=load("./electron/bridges/sshBridge.cjs");
    ssh.init({sessions,electronModule:require("electron")});
    ssh.registerHandlers({
      handle(name,handler) { if (!channels.has(name)) { channels.add(name); ipcMain.handle(name,handler); } },
      on(name,handler) { if(name.startsWith("netcatty:ssh:")) ipcMain.on(name,handler); },
    });
  }
  if (["--script-runs","--script-banner"].includes(process.argv[4])) {
    const scripts = load("./electron/bridges/scriptBridge.cjs");
    scripts.init({sessions,electronModule:require("electron"),terminalBridge:bridge,getMainWindow:()=>win});
    scripts.registerHandlers(ipcMain);
  }
  ipcMain.handle("netcatty:local:homedir",load("./electron/bridges/localFsBridge.cjs").getHomeDir);
  web.on("console-message",event => {if (event.level !== "debug") console.error(event.message);});
  web.debugger.attach("1.3");
  const read = expr => web.executeJavaScript(expr);
  const until = async (name,fn) => {
    const deadline = Date.now()+7500;
    while (Date.now()<deadline) {const val = await fn(); if(val) return val; await delay(30);}
    throw Error("Timed out: "+name+" "+JSON.stringify(await read("({...window.state, text:document.body.innerText.slice(-800)})")));
  };
  async function button(label) {
    const el = `[...document.querySelectorAll("header button")].find(e => e.textContent === ${JSON.stringify(label)})`;
    await until("button " + label,()=>read("Boolean("+el+")"));
    const point = await read(`(() => { const b=(${el}).getBoundingClientRect(); return {x:b.x+b.width/2,y:b.y+b.height/2}; })()`);
    for(const type of ["mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button:"left",clickCount:1,...point});
  }
  ipcMain.handle("netcatty:window:openSession",async (event,payload) => {
    assert.equal(event.sender,web);
    assert(!Object.hasOwn(payload,"inheritedCwd"));
    peer = new BrowserWindow({width:900,height:650,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
    await peer.loadURL("app://netcatty/index.html?peer");
    await until("peer ready",()=>peer.webContents.executeJavaScript("Boolean(window.peerReady)"));
    await peer.webContents.executeJavaScript('window.edit("updated")');
    peer.webContents.send("netcatty:window:openSession",payload);
    return {success:true};
  });
  await win.loadURL("app://netcatty/index.html"); win.focus();
  const file = path.join(dir,"startup");
  const lines = () => fs.existsSync(file) ? fs.readFileSync(file,"utf8").trimEnd().split("\n") : [];
  async function launch(label,expected,expectedCwd=dir,startupDir=expectedCwd,duringStart) {
    if(label.startsWith("Restore")) {
      const old=requests.at(-1).sessionId;
      await button("Leave");
      await until("previous renderer teardown",()=>!sessions.has(old));
    }
    const before=requests.length, previous=lines();
    let resume;
    beforeStart=duringStart ? new Promise(resolve=>{resume=resolve;}) : null;
    try {
      await button(label);
      await until(label+" opened a new PTY",()=>requests.length===before+1);
      if (duringStart) await duringStart();
    } finally {
      beforeStart=null;
      resume?.();
    }
    const sid=requests.at(-1).sessionId;
    await until("process for "+sid,()=>sessions.has(sid));
    await until("shell reached expected cwd",()=>{
      try {return fs.realpathSync("/proc/"+sessions.get(sid).proc.pid+"/cwd")===expectedCwd;} catch {return false;}
    });
    if(expected) await until(label+" executed "+expected,()=>lines().length===previous.length+1);
    const marker=path.join(dir,"tty-"+before), quote=s=>"'"+s.replaceAll("'","'\\''")+"'";
    bridge.writeToSession({sender:owners.get(sid)},{sessionId:sid,data:"{ tty; pwd -P; } > "+quote(marker)+"\r"});
    await until("shell acknowledged input",()=>fs.existsSync(marker)&&fs.readFileSync(marker,"utf8").trim().split("\n").length===2);
    assert.match(fs.readFileSync(marker,"utf8"),/^\/dev\/pts\//);
    assert.equal(fs.readFileSync(marker,"utf8").trim().split("\n")[1],expectedCwd);
    assert.equal(requests.at(-1).cwd,startupDir);
    if(expected) assert.equal(fs.readFileSync(path.join(dir,"startup-cwds"),"utf8").trim().split("\n").at(-1),expectedCwd);
    assert.deepEqual(lines(),expected?[...previous,expected]:previous);
    console.log(label,expected ?? "no startup command","on",sid);
  }
  if (process.argv[4] === "--screen-export"){
    await button("Connect");
    const runner = process.env.NETCATTY_MENU_CLEAR === "1" ? "./terminal-clear-reference.cjs"
      : process.env.NETCATTY_MENU_SHORTCUTS === "1" ? "./terminal-menu-shortcuts-reference.cjs"
      : process.env.NETCATTY_MENU_GEOMETRY === "1"
      ? "./terminal-menu-geometry-reference.cjs" : "./screen-export-reference.cjs";
    await require(runner)({web,read,until,win,dir,sessions,requests,exportsSeen,exportResults});
    return;
  }
  if (process.argv[4] === "--script-banner") {
    await button("Connect");
    await require("./script-banner-inspect.cjs")({web,until,read,button,remote:splitRemote});
    return;
  }
  if (process.argv[4] === "--script-runs") {
    await button("Connect");
    await require("./script-run-inspect.cjs")({web,until,read,button,remote:splitRemote});
    return;
  }
  if(process.argv[4]?.startsWith("--parts-")) {
    await button("Connect");
    await require("./prompt-parts-reference.cjs")({web,until,read,dir,remote:splitRemote});
    return;
  }
  await launch("Connect","original");
  if (process.argv[4]) {
    await require("./force-prompt-line-reference.cjs")({web, until, read, enabled:process.argv[4] === "--prompt-on"});
    return;
  }
  const child = path.join(dir,"child");
  const edit = value => read("window.edit("+JSON.stringify(value)+")");
  const editWhileStarting = async (editValue,expectCommand) => {
    await edit(editValue);
    await until("vault edit published during start",()=>read(expectCommand
      ? 'window.state.command?.includes("updated")'
      : 'window.state.command === undefined'));
  };
  await launch("Reconnect","updated",dir,dir,()=>editWhileStarting("updated",true));
  await launch("Reconnect",null,dir,dir,()=>editWhileStarting("args",false));
  await edit("updated");
  await launch("Reconnect","updated");
  for (const change of ["directory","shell","args","empty"]) {
    await edit(change);
    await launch("Reconnect",null);
  }
  await edit("updated");
  await launch("Restore","updated",dir,dir);
  await launch("Restore cwd","updated",child,dir);
  await edit("args");
  await launch("Restore cwd",null,child,dir);
  // A legacy session with no args snapshots the dial's effective target, but the
  // live resolved host can move to different args while the attach is pending.
  const changeLegacyArgs = async () => {
    await edit("args");
    await until("legacy live host changed target",()=>read('window.state.command?.includes("edited target")'));
  };
  await edit("updated");
  await launch("Restore missing args","updated",dir,dir,changeLegacyArgs);
  assert.deepEqual(requests.at(-1).shellArgs,["--noprofile","--norc"]);
  await edit("empty");
  await launch("Restore missing args",null,dir,dir,changeLegacyArgs);
  await launch("Restore missing args","edited target");
  assert.deepEqual(requests.at(-1).shellArgs,["-i"]);
  await launch("Restore empty args",null);
  assert.equal(requests.at(-1).shellArgs,undefined);
  await edit("missing-shell");
  await button("Leave");
  await until("previous process closed",()=>!sessions.has(requests.at(-1).sessionId));
  const failedBefore=requests.length;
  await button("Restore failed");
  await until("restored shell reported failure",()=>read('window.state.status === "disconnected" && document.body.innerText.includes("Press Enter")'));
  assert.equal(requests.length,failedBefore+1);
  assert(!sessions.has(requests.at(-1).sessionId));
  fs.symlinkSync("/bin/bash",path.join(dir,"shell-link"));
  await launch("Reconnect","recovered");
  await edit("updated");
  await launch("Connect","updated");
  const previous=requests.length, sid=requests.at(-1).sessionId;
  bridge.writeToSession({sender:web},{sessionId:sid,data:"exit 27\r"});
  await until("real local shell exit",()=>!sessions.has(sid));
  await delay(5300);
  assert.equal(requests.length,previous);
  assert.deepEqual(await read("window.localRetryEligibility()"),{error:false,closed:false,loop:false});
  console.log("Local PTY exit did not spawn an automatic retry; the app also excludes local transport errors, closes and active retry loops.");
  await launch("Reconnect","updated");
  for(const name of ["Split","Copy","Duplicate"]) await launch(name,"updated");
  await read("window.trackCwd("+JSON.stringify(child)+")");
  for(const name of ["Split","Copy","Duplicate"]) await launch(name,null,child);
  await launch("Connect","updated");
  const sourceSession=requests.at(-1).sessionId;
  bridge.writeToSession({sender:web},{sessionId:sourceSession,data:"cd -- '"+child+"'\r"});
  await until("live source changed directory",()=>fs.realpathSync("/proc/"+sessions.get(sourceSession).proc.pid+"/cwd")===child);
  await launch("New window","updated");
  assert.equal(owners.get(requests.at(-1).sessionId),peer.webContents);
  assert.notEqual(sourceSession,requests.at(-1).sessionId);
  assert(sessions.has(sourceSession));
  peer.close();
  const beforeRestore=requests.length;
  const panes=["solo","focus-1","focus-2","split-1","split-2"];
  await button("Restore five");
  await until("five restored panes launched without selection",()=>requests.length===beforeRestore+panes.length);
  await until("all five PTYs ran their own command",()=>panes.every(id=>lines().includes(id)));
  const restoredPids=panes.map(id=>sessions.get(id).proc.pid);
  assert.equal(new Set(restoredPids).size,5);
  for(const pid of restoredPids) assert.equal(fs.realpathSync("/proc/"+pid+"/cwd"),child);
  const visible = () => read('[...document.querySelectorAll("[data-section=terminal-split-pane]:not([inert])")].map(el=>el.dataset.sessionId)');
  for(const [label,want] of [[null,["focus-1"]],["Other focus pane",["focus-2"]],["Split tab",["split-1","split-2"]],["Solo tab",["solo"]]]) {
    if(label) await button(label);
    await until("visible "+want,async()=>JSON.stringify(await visible())===JSON.stringify(want));
    assert.equal(requests.length,beforeRestore+5);
    assert.deepEqual(panes.map(id=>sessions.get(id).proc.pid),restoredPids);
  }
  console.log("Five restored PTYs started immediately, including hidden solo, hidden focus and background split panes; switching focus, split and solo reused all five PIDs.");
  bridge.cleanupAllSessions();
}
if (process.versions.electron) {
  exercise().then(() => require("electron").app.quit()).catch(e => {console.error(e);require("electron").app.exit(1);});
} else run().catch(e => {console.error(e);process.exitCode=1;});
