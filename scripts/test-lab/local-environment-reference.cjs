// Linux Electron renderer → preload → terminalBridge → node-pty environment comparison.
// Usage: xvfb-run -a node scripts/test-lab/local-environment-reference.cjs /path/to/Netcatty
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {createRequire} = require("node:module");
const {execFileSync} = require("node:child_process");

const variable = "NETCATTY_LOCAL_ENV_PROBE";
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));

async function run() {
  const source = path.resolve(process.argv[2] || "../netcatty");
  const load = createRequire(path.join(source,"package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-local-env-"));
  try {
    const ts = load("typescript");
    const view = ts.createSourceFile("AppView.tsx",fs.readFileSync(path.join(source,"application/app/AppView.tsx"),"utf8"),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);
    const dialogs = [];
    function visit(node) {
      if (ts.isJsxSelfClosingElement(node) && node.tagName.getText() === "AddToWorkspaceDialog") dialogs.push(node.getText());
      ts.forEachChild(node,visit);
    }
    visit(view);
    assert.equal(dialogs.length,1);
    const fixture = fs.readFileSync(path.join(__dirname,"fixtures/local-environment-reference.jsx"),"utf8")
      .replace("/* APPVIEW_DIALOG */",() => dialogs[0]);
    load("esbuild").buildSync({absWorkingDir:source,stdin:{contents:fixture,resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
      define:{__PROBE_DIR__:JSON.stringify(dir),"process.env.NODE_ENV":'"production"'},
      loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl"},outfile:path.join(dir,"renderer.js")});
    fs.mkdirSync(path.join(dir,"group-home"));
    fs.writeFileSync(path.join(dir,"index.html"),'<!doctype html><div id="root"></div><script type="module" src="renderer.js"></script>');
    execFileSync(load("electron"),[__filename,source,dir],{stdio:"inherit",timeout:90000,
      env:{...process.env,[variable]:"parent-value"}});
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
    if (pathname === "/index.html") return new Response(fs.readFileSync(path.join(dir,"index.html")),{headers:{"Content-Type":"text/html"}});
    if (pathname === "/renderer.js") return new Response(fs.readFileSync(path.join(dir,"renderer.js")),{headers:{"Content-Type":"text/javascript"}});
    return new Response(null,{status:404});
  });
  const load = createRequire(path.join(source,"package.json"));
  const {resolvePreloadPath,resolvePreloadWebPreferences} = load("./electron/preloadPath.cjs");
  const preload = resolvePreloadPath(path.join(source,"electron"));
  const win = new BrowserWindow({width:1000,height:760,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
  const web = win.webContents, bridge = load("./electron/bridges/terminalBridge.cjs");
  const sessions = new Map(), requests = new Map(), writes = [];
  bridge.init({sessions,electronModule:require("electron")});
  app.on("before-quit",() => bridge.cleanupAllSessions());
  // Observe the unmodified preload payloads before forwarding to the production IPC handlers.
  bridge.registerHandlers({
    handle(channel,handler) {ipcMain.handle(channel,(event,...args) => {
      if (channel === "netcatty:local:start") requests.set(args[0].sessionId,args[0]);
      return handler(event,...args);
    });},
    on(channel,handler) {ipcMain.on(channel,(event,...args) => {
      if (channel === "netcatty:write") writes.push(args[0]);
      return handler(event,...args);
    });}
  });
  web.on("console-message",event => {if (event.level === "error") console.error(event.message);});
  web.debugger.attach("1.3");
  const read = expr => web.executeJavaScript(expr);
  const until = async (name,fn) => {
    const deadline = Date.now()+7500;
    while (Date.now()<deadline) {const val = await fn(); if(val) return val; await delay(30);}
    throw Error("Timed out: "+name+" "+JSON.stringify(await read("window.facts")));
  };
  const click = async (selector,label) => {
    const expr = `[...document.querySelectorAll(${JSON.stringify(selector)})].find(el => !el.disabled && el.textContent.trim() === ${JSON.stringify(label)})`;
    await until(label,() => read(`Boolean(${expr})`));
    const pos = await read(`(() => {const e=${expr},r=e.getBoundingClientRect();return{x:r.x+r.width/2,y:r.y+r.height/2};})()`);
    for (const type of ["mouseMoved","mousePressed","mouseReleased"]) await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,...pos,button:"left",clickCount:1});
  };
  await win.loadURL("app://netcatty/index.html");
  win.focus();
  const quote = x => "'"+x.replaceAll("'","'\\''")+"'";
  const expectedShellEnv = [os.homedir(),"parent-value","xterm-256color","truecolor"];
  async function measure(kind,id,expected,expectedCwd) {
    const report = path.join(dir,"observed-"+kind);
    const command = "{ tty; pwd -P; printenv HOME "+variable+" TERM COLORTERM; } > "+quote(report)+"\r";
    await read(`window.netcatty.writeToSession(${JSON.stringify(id)},${JSON.stringify(command)})`);
    await until(kind+" terminal prints environment",() => fs.existsSync(report) && fs.readFileSync(report,"utf8").endsWith("truecolor\n"));
    const [tty,cwd,...values] = fs.readFileSync(report,"utf8").trimEnd().split("\n");
    assert.match(tty,/^\/dev\/pts\/\d+$/);
    assert.equal(cwd,fs.realpathSync(expectedCwd));
    assert.deepEqual(values,expected);
    assert.equal(fs.realpathSync("/proc/"+sessions.get(id).proc.pid+"/cwd"),cwd);
    return {tty,cwd,HOME:values[0],[variable]:values[1],TERM:values[2],COLORTERM:values[3]};
  }
  for (const kind of ["saved","append","create"]) {
    if (kind === "saved") await click("button","Connect saved");
    else {
      await click("button",kind === "append" ? "Append picker" : "Create picker");
      await click("span",kind); await click("button","Add 1");
    }
    const facts = await until(kind+" session",() => read(`window.facts[${JSON.stringify(kind)}]`));
    await until(kind+" real PTY",() => sessions.has(facts.id));
    assert.deepEqual(facts.groupEnv,[{name:"HOME",value:path.join(dir,"group-home")},{name:variable,value:"group-value"}]);
    const req = requests.get(facts.id);
    assert.deepEqual(req.env,{TERM:"vt100"});
    assert.equal(req.cwd,"~");
    const marker = path.join(dir,"startup-"+kind);
    if (kind !== "create") {
      await until(kind+" saved startup command",() => fs.existsSync(marker) && fs.readFileSync(marker,"utf8").includes("parent-value"));
      assert.deepEqual(fs.readFileSync(marker,"utf8").trimEnd().split("\n"),expectedShellEnv.slice(0,2));
    }
    const startupWrites = writes.filter(w => w.sessionId === facts.id).map(w => w.data);
    assert.equal(startupWrites.join("").includes("printenv HOME "+variable),kind !== "create");
    assert(!startupWrites.join("").includes("export "));
    const actual = await measure(kind,facts.id,expectedShellEnv,os.homedir());
    if (kind === "create") assert(!fs.existsSync(marker));
    console.log(kind,JSON.stringify({request:{env:req.env,cwd:req.cwd},child:actual,startupWrites:startupWrites.length}));
  }
  const explicit = {sessionId:"explicit-bridge",shell:"/bin/bash",shellArgs:["--noprofile","--norc"],cwd:"~",
    env:{HOME:path.join(dir,"group-home"),[variable]:"group-value",TERM:"vt100",COLORTERM:"requested-color"}};
  await read(`window.netcatty.startLocalSession(${JSON.stringify(explicit)})`);
  const actual = await measure("explicit",explicit.sessionId,[explicit.env.HOME,"group-value","xterm-256color","truecolor"],os.homedir());
  console.log("explicit preload/bridge",JSON.stringify({request:{env:requests.get(explicit.sessionId).env,cwd:explicit.cwd},child:actual}));
  win.close();
}
if (process.versions.electron) {
  exercise().then(() => require("electron").app.quit()).catch(e => {console.error(e);require("electron").app.exit(1);});
} else run().catch(e => {console.error(e);process.exitCode=1;});
