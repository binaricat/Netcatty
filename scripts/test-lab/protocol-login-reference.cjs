// Linux. xvfb-run -a node scripts/test-lab/protocol-login-reference.cjs /path/to/Netcatty
// The 65-second quiet-serial fallback uses real wall-clock time.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const {createRequire} = require("node:module");
const {execFileSync,spawn} = require("node:child_process");
const {once} = require("node:events");

const delay = ms => new Promise(resolve => setTimeout(resolve,ms));
async function until(label,predicate,timeout=6000) {
  const deadline = Date.now()+timeout;
  do {
    if (await predicate()) return;
    await delay(25);
  } while (Date.now()<deadline);
  throw Error("Timed out waiting for "+label);
}

async function run() {
  const source = path.resolve(process.argv[2] || "../netcatty");
  const load = createRequire(path.join(source,"package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-login-reference-"));
  try {
    const contents = fs.readFileSync(path.join(__dirname,"fixtures/protocol-login-reference.jsx"),"utf8");
    load("esbuild").buildSync({absWorkingDir:source,stdin:{contents,resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
      alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
      define:{"process.env.NODE_ENV":'"production"'},
      loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl"},outfile:path.join(dir,"renderer.js")});
    fs.writeFileSync(path.join(dir,"index.html"),'<!doctype html><div id="root"></div><script type="module" src="renderer.js"></script>');
    execFileSync(load("electron"),[__filename,source,dir],{env:{...process.env,TMPDIR:dir},stdio:"inherit",timeout:125000});
  } finally { fs.rmSync(dir,{recursive:true,force:true}); }
}

async function createEndpoint(protocol) {
  let received = "";
  const chunks = [];
  function observe(bytes) {
    received += bytes.toString("latin1");
    chunks.push({at:Date.now(),received});
  }
  const result = {read:()=>received, chunks};
  if (protocol === "telnet") {
    let socket;
    const server = net.createServer(connection => {
      socket = connection;
      socket.on("data",observe);
      socket.on("error",()=>{});
      socket.write(Buffer.from([255,251,1])); // IAC WILL ECHO. The client must negotiate DO ECHO.
    });
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    return {...result,port:server.address().port,send:text=>socket.write(text),close:()=>{socket?.destroy();server.close();}};
  }
  // A Linux PTY slave is opened by the unmodified serialport module. The peer
  // reads/writes the master; stdout carries bytes and stderr announces the path.
  const helper = spawn("python3",["-u","-c",[
    "import os, pty, select, sys, tty",
    "master, slave = pty.openpty(); tty.setraw(slave)",
    "print(os.ttyname(slave), file=sys.stderr, flush=True)",
    "while True:",
    " for fd in select.select([master, 0], [], [])[0]:",
    "  chunk = os.read(fd, 65536)",
    "  if not chunk: sys.exit()",
    "  os.write(1 if fd == master else master, chunk)",
  ].join("\n")],{stdio:["pipe","pipe","pipe"]});
  helper.stdout.on("data",observe);
  const [portPath] = await once(helper.stderr,"data");
  assert.match(portPath.toString(),/^\/dev\/pts\/\d+\s*$/);
  return {...result,portPath:portPath.toString().trim(),send:text=>helper.stdin.write(text),close:()=>helper.stdin.end()};
}

async function exercise() {
  const {app,BrowserWindow,ipcMain,protocol} = require("electron");
  protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
  const [source,dir] = process.argv.slice(2);
  const load = createRequire(path.join(source,"package.json"));
  app.setPath("userData",path.join(dir,"profile"));
  await app.whenReady();
  protocol.handle("app",request=>{
    const file = new URL(request.url).pathname.slice(1);
    if (file !== "index.html" && file !== "renderer.js") return new Response(null,{status:404});
    return new Response(fs.readFileSync(path.join(dir,file)),{headers:{"Content-Type":file.endsWith(".js")?"text/javascript":"text/html"}});
  });
  const {resolvePreloadPath,resolvePreloadWebPreferences} = load("./electron/preloadPath.cjs");
  const preload = resolvePreloadPath(path.join(source,"electron"));
  const win = new BrowserWindow({width:900,height:620,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
  const web = win.webContents;
  const sessions = new Map(), boots = new Map(), endpoints = [];
  const bridge = load("./electron/bridges/terminalBridge.cjs");
  bridge.init({sessions,electronModule:require("electron")});
  bridge.registerHandlers({
    handle(channel,handler) {
      ipcMain.handle(channel,(event,...args)=>{
        if (channel === "netcatty:serial:start" || channel === "netcatty:telnet:start") {
          boots.set(args[0].sessionId,args[0].bootEpoch);
        }
        return handler(event,...args);
      });
    },
    on:(channel,handler)=>ipcMain.on(channel,handler),
  });
  const read = expression => web.executeJavaScript(expression);
  web.on("console-message",event=>{if(event.level==="error")console.error(event.message);});
  await win.loadURL("app://netcatty/index.html"); win.focus();
  await until("real Terminal renderer",()=>read('typeof window.openLoginProbe === "function"'));

  async function open(protocol,name,credentials) {
    const ep = await createEndpoint(protocol);
    endpoints.push(ep);
    const id = protocol+"-"+name, marker = "START_"+id;
    const host = {id,protocol,hostname:"127.0.0.1",label:id,os:"linux",tags:[],username:"",...credentials,
      port:ep.port,startupCommand:marker};
    const serialConfig = protocol==="serial" ? {path:ep.portPath,baudRate:115200,dataBits:8,stopBits:1,parity:"none",flowControl:"none"} : undefined;
    await read('window.openLoginProbe('+JSON.stringify({id,host,serialConfig})+')');
    await until(id+" connected",()=>read('window.loginStatus['+JSON.stringify(id)+'] === "connected"'));
    assert(Number.isInteger(boots.get(id)));
    if (protocol === "telnet") {
      await until(id+" Telnet DO ECHO",()=>ep.read().includes(Buffer.from([255,253,1]).toString("latin1")));
    }
    return {ep,id,marker,attached:Date.now()};
  }
  async function key(probe,keyCode) {
    await read('document.querySelector('+JSON.stringify("#"+probe.id+" textarea.xterm-helper-textarea")+').focus()');
    web.sendInputEvent({type:"keyDown",keyCode});
    if (keyCode !== "Return") web.sendInputEvent({type:"char",keyCode});
    web.sendInputEvent({type:"keyUp",keyCode});
  }
  function inject(action,id,epoch) {
    web.send("netcatty:telnet:auto-login-"+action,{sessionId:id,bootEpoch:epoch});
  }
  async function seen(p,text) { await until(p.id+" wire "+JSON.stringify(text),()=>p.ep.read().includes(text)); }
  async function afterPrompt(p,prompt,expected) { p.ep.send("\r\n"+prompt); await seen(p,expected); }
  async function quiet(p) {
    await delay(200);
    assert(!p.ep.read().includes(p.marker),p.id+" premature startup: "+JSON.stringify(p.ep.read()));
  }
  async function afterUncredentialedConnect(probe,protocolName) {
    if (protocolName==="serial") await seen(probe,probe.marker+"\r");
    else {
      probe.ep.send("\r\nlab> ");
      await quiet(probe);
    }
    console.log(protocolName,"without credentials:",protocolName==="serial"?"immediate startup":"no startup, even with a shell prompt");
  }
  try {
    const all = {username:"lab-user",password:"lab-value"};
    const quietSerial = await open("serial","quiet",all);
    const quietTelnet = await open("telnet","quiet",all);
    const rejected = await open("serial","rejected",all);
    await afterPrompt(rejected,"login:","lab-user\r");
    await afterPrompt(rejected,"Password:","lab-value\r");
    rejected.ep.send("\r\nPassword:");
    const latePrompt = await open("serial","late-prompt",all);
    const cancelled = [rejected,latePrompt];
    for (const protocolName of ["telnet","serial"]) {
      const complete = await open(protocolName,"wake",all);
      const oldEpoch = boots.get(complete.id), oldSession = sessions.get(complete.id);
      await read('window.reconnectLoginProbe('+JSON.stringify(complete.id)+')');
      await until(complete.id+" replaced its old connection",()=>boots.get(complete.id)>oldEpoch
        && sessions.has(complete.id) && sessions.get(complete.id)!==oldSession);
      await until(complete.id+" reattached",()=>read('window.loginStatus['+JSON.stringify(complete.id)+'] === "connected"'));
      const epoch = boots.get(complete.id);
      for (const action of ["complete","cancelled"]) {
        inject(action,"other-session",epoch);
        inject(action,complete.id,oldEpoch);
      }
      await quiet(complete);
      await key(complete,"Return");
      await seen(complete,"\r");
      const first = complete.ep.read().length;
      complete.ep.send("\r\nPress RETURN to continue");
      await until(complete.id+" answers continue after Enter",()=>complete.ep.read().slice(first).includes("\r"));
      await afterPrompt(complete,"login:","lab-user\r");
      await afterPrompt(complete,"Password:","lab-value\r");
      await quiet(complete);
      await afterPrompt(complete,"lab> ",complete.marker+"\r");
      assert.equal(complete.ep.read().split(complete.marker).length,2);
      console.log(protocolName,"bare Enter and continue wake, username, password, shell prompt, one startup; unrelated session and boot events ignored");

      const partial = await open(protocolName,"partial",{username:"lab-user"});
      await afterPrompt(partial,"login:","lab-user\r");
      partial.ep.send("\r\nPassword:");
      await quiet(partial);
      partial.ep.send("\r\nlab> ");
      if (protocolName==="telnet") await seen(partial,partial.marker+"\r");
      else { await quiet(partial); cancelled.push(partial); }
      console.log(protocolName,"username-only password prompt and subsequent shell prompt verified");

      const manual = await open(protocolName,"takeover",all);
      await key(manual,"x");
      await seen(manual,"x");
      for (const prompt of ["login:","Password:","lab> "]) {
        manual.ep.send("\r\n"+prompt);
        await quiet(manual);
      }
      assert(!manual.ep.read().includes("lab-user"));
      cancelled.push(manual);
      const midway = await open(protocolName,"enter-mid-login",all);
      await afterPrompt(midway,"login:","lab-user\r");
      const beforeEnter = midway.ep.read().length;
      await key(midway,"Return");
      await until(midway.id+" received user Enter",()=>midway.ep.read().slice(beforeEnter).includes("\r"));
      midway.ep.send("\r\nPassword:");
      await quiet(midway);
      midway.ep.send("\r\nlab> ");
      await quiet(midway);
      assert(!midway.ep.read().includes("lab-value"));
      cancelled.push(midway);
      const noAuth = await open(protocolName,"no-creds",{});
      await afterUncredentialedConnect(noAuth,protocolName);
      if (protocolName==="telnet") cancelled.push(noAuth);
      const passwordOnly = await open(protocolName,"password-only",{password:""});
      passwordOnly.ep.send("\r\nlogin:");
      await seen(passwordOnly,"\r");
      const afterUser = passwordOnly.ep.read().length;
      passwordOnly.ep.send("\r\nPassword:");
      await until(passwordOnly.id+" submitted the explicitly empty password",()=>passwordOnly.ep.read().slice(afterUser).includes("\r"));
      await afterPrompt(passwordOnly,"lab> ",passwordOnly.marker+"\r");
      console.log(protocolName,"typed key cancelled login and startup; explicit blank username/password exchanged and startup ran");

    }
    // After the backend's 60s login window a late first password prompt cancels the 65s fallback.
    await delay(Math.max(0,latePrompt.attached+61000-Date.now()));
    latePrompt.ep.send("\r\nPassword:");
    const elapsed = Date.now()-quietSerial.attached;
    await delay(Math.max(0,63000-elapsed));
    await quiet(quietSerial);
    await until("65s serial fallback",()=>quietSerial.ep.read().includes(quietSerial.marker),7000);
    const milliseconds = quietSerial.ep.chunks.find(chunk=>chunk.received.includes(quietSerial.marker)).at-quietSerial.attached;
    assert(milliseconds>=64000 && milliseconds<70000,String(milliseconds));
    await delay(Math.max(0,Math.max(...cancelled.map(p=>p.attached))+65750-Date.now()));
    for (const probe of [quietTelnet,...cancelled]) await quiet(probe);
    assert(!latePrompt.ep.read().includes("lab-value"));
    console.log("Quiet serial PTY startup after",milliseconds,"ms; quiet Telnet, partial/rejected/late-prompt serial and manual takeover stayed silent.");
  } finally {
    bridge.cleanupAllSessions();
    for (const ep of endpoints) ep.close();
  }
}

if (process.versions.electron) {
  exercise().then(()=>require("electron").app.quit()).catch(err=>{console.error(err);require("electron").app.exit(1);});
} else run().catch(err=>{console.error(err);process.exitCode=1;});
