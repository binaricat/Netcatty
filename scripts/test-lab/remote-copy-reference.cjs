// Run under X11 with the installed Electron checkout passed as the first argument.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const {execFileSync} = require("node:child_process");
const {createRequire} = require("node:module");
const {generateKeyPairSync} = require("node:crypto");
const delay = ms => new Promise(resolve=>setTimeout(resolve,ms));

async function run() {
  const source=path.resolve(process.argv[2] || "../netcatty"), load=createRequire(path.join(source,"package.json"));
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-remote-copy-"));
  try {
    if(process.argv.includes("--focus-row-menu") || process.argv.includes("--menu-style") || process.argv.includes("--reconnect-state")) {
      const {createServer}=await import(load.resolve("vite"));
      const tailwind=(await import(load.resolve("@tailwindcss/vite"))).default;
      const server=await createServer({root:source,configFile:false,plugins:[tailwind()],
        logLevel:"error",server:{middlewareMode:true},optimizeDeps:{noDiscovery:true}});
      try {fs.writeFileSync(path.join(dir,"app.css"),(await server.transformRequest("/index.css?direct")).code);}
      finally {await server.close();}
    }
    const tabSource=fs.readFileSync(path.join(source,"components/TopTabs.tsx"),"utf8");
    const bulk=tabSource.match(/const renderBulkCloseItems = useCallback\(\(anchorId: string\) => \{([\s\S]+?)\n  \}, \[onCloseTabsBatch, orderedTabs, t\]\);/);
    assert(bulk,"release top-tab bulk actions");
    const fixture=fs.readFileSync(path.join(__dirname,"fixtures/remote-copy-reference.jsx"),"utf8")
      .replace("/* RELEASE_BULK_CLOSE_BODY */",()=>bulk[1])
      .replace("/* ROAMING_TEST_HOST */", () => (process.env.NETCATTY_MOSH_COPY || process.env.NETCATTY_ET_COPY) ? JSON.stringify(JSON.parse(process.env.NETCATTY_CWD_FIXTURE)[0]) + " ??" : "");
    load("esbuild").buildSync({absWorkingDir:source,stdin:{
      contents:fixture,
      resolveDir:source,loader:"jsx"}, jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
      alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
      define:{"process.env.NODE_ENV":'"production"'},loader:{".svg":"dataurl",".png":"dataurl",".wasm":"dataurl"},
      outfile:path.join(dir,"renderer.js")});
    execFileSync(load("electron"),[__filename,source,dir,...process.argv.slice(3)],{stdio:"inherit",timeout:150000,env:{...process.env,TMPDIR:dir}});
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
    : new URL(request.url).pathname==="/app.css"
    ? new Response(fs.readFileSync(path.join(dir,"app.css")),{headers:{"Content-Type":"text/css"}})
    : new Response('<!doctype html>'+ (fs.existsSync(path.join(dir,"app.css"))?'<link rel="stylesheet" href="app.css">':'') +'<style>header{position:relative;z-index:10} [data-tab-id]{min-width:75px;cursor:pointer}</style><div id="root"></div><script type="module" src="renderer.js"></script>',{headers:{"Content-Type":"text/html"}}));
  const {resolvePreloadPath,resolvePreloadWebPreferences}=load("./electron/preloadPath.cjs");
  const preload=resolvePreloadPath(path.join(source,"electron"));
  const sessions=new Map(), requests=[], servers=[], channels=[];
  const terminal=load("./electron/bridges/terminalBridge.cjs"), ssh=load("./electron/bridges/sshBridge.cjs");
  const deps={sessions,electronModule:electron};
  terminal.init(deps); ssh.init(deps);
  const registered=new Set();
  const registrar={
    handle(name,handler){
      if(registered.has(name)) return;
      registered.add(name);
      ipcMain.handle(name,(event,...args)=>{
        if (args[0]?.sessionId && args[0]?.hostname) requests.push({...args[0],owner:event.sender.id});
        return handler(event,...args);
      });
    },
    on:(...args)=>ipcMain.on(...args)
  };
  terminal.registerHandlers(registrar); ssh.registerHandlers(registrar);
  const key=generateKeyPairSync("rsa",{modulusLength:2048}).privateKey.export({format:"pem",type:"pkcs1"});
  let nextConnection=0;
  async function listen(protocolName, holds, observer) {
    let server;
    if(protocolName==="telnet") {
      server=net.createServer(socket=>{
        const channel={connection:++nextConnection,port:server.address().port,text:""};
        channels.push(channel);
        socket.on("error",()=>{});
        let stage=0;
        socket.on("data",data=>{
          channel.text+=data.toString("latin1");
          if(stage===0 && channel.text.includes("lab")) {stage++; socket.write("Password: ");}
          if(stage===1 && channel.text.includes("fixture-only")) {stage++; socket.write("Welcome\r\nlab@localhost:~$ ");}
        });
        socket.write("login: ");
      });
    } else {
      server=new (load("ssh2").Server)({hostKeys:[key]},client=>{
        const connection=++nextConnection;
        observer?.onClient(client, connection);
        let username;
        client.on("error",()=>{});
        client.on("authentication",auth=>{
          if(auth.method==="password" && auth.password==="fixture-only") {
            username=auth.username;
            if (holds) holds.push({accept:()=>auth.accept(),drop:()=>client.end(), client});
            else auth.accept();
          } else auth.reject(["password"]);
        });
        client.on("ready",()=>client.on("session",accept=>{
          const session=accept();
          observer?.onSession(session, connection);
          session.on("pty",accept=>accept?.()).on("env",accept=>accept?.());
          session.on("exec",accept=>{const stream=accept(); stream.exit(0); stream.end();});
          session.on("shell",accept=>{
            const stream=accept(), channel={connection,username,port:server.address().port,text:""};
            channels.push(channel);
            stream.on("data",data=>{channel.text+=data.toString();});
            stream.write("Terminal ready\r\n$ ");
          });
        }));
      });
    }
    await new Promise((resolve,reject)=>server.once("error",reject).listen(0,"127.0.0.1",resolve));
    servers.push(server);
    return server.address().port;
  }
  async function until(label,fn) {
    const deadline=Date.now()+11000;
    while(Date.now()<deadline) {const value=await fn(); if(value) return value; await delay(40);}
    throw Error("Timed out "+label+"; requests="+JSON.stringify(requests.map(r=>[r.sessionId,r.hostname,r.port,r.username,r.sourceSessionId,r.reuseTransport]))+
      "; connections="+JSON.stringify(channels));
  }
  async function makeWindow(query) {
    const win=new BrowserWindow({width:1100,height:700,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
    win.webContents.debugger.attach("1.3");
    win.webContents.on("console-message",e=>{if(e.level==="error") console.error(e.message);});
    await win.loadURL("app://netcatty/index.html?"+query);
    await until("renderer ready",()=>win.webContents.executeJavaScript("Boolean(window.setup)"));
    return win;
  }
  let query, peer;
  ipcMain.handle("netcatty:window:openSession",async(event,payload)=>{
    peer=await makeWindow(query+"&peer");
    await until("peer ready",()=>peer.webContents.executeJavaScript("Boolean(window.peerReady)"));
    if(!query.includes('focusRows')) {
      const version = process.env.NETCATTY_MOSH_COPY ? "deleted" : "updated";
      await peer.webContents.executeJavaScript('window.setup.change('+JSON.stringify(version)+')');
    }
    peer.webContents.send("netcatty:window:openSession",payload);
    return {success:true};
  });
  async function click(win,expr,button,twice=false) {
    const web=win.webContents, point=await until("visible control "+expr,()=>web.executeJavaScript(
      '(()=>{const e='+expr+'; if(!e)return null;const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()'));
    await web.debugger.sendCommand("Input.dispatchMouseEvent",{type:"mouseMoved",...point});
    for(let n=1;n<=(twice?2:1);n++) for(const type of ["mousePressed","mouseReleased"])
      await web.debugger.sendCommand("Input.dispatchMouseEvent",{type,button,clickCount:n,...point});
  }
  try {
    if (process.env.NETCATTY_ET_COPY) {
      const host=JSON.parse(process.env.NETCATTY_CWD_FIXTURE)[0];
      const ports=JSON.parse(fs.readFileSync(path.join(process.env.NETCATTY_ET_DIR,"ports.json"),"utf8"));
      query=new URLSearchParams({protocol:"ssh",ports:JSON.stringify([host.port,ports.altssh]),etAlternate:String(ports.second)}).toString();
      await require("./et-copy-reference.cjs")({makeWindow,click,until,query,requests,host});
      return;
    }
    if (process.argv.includes("--ssh-idle-channels")) {
      return await require("./ssh-idle-channels-reference.cjs")({
        listen, makeWindow, until, requests, channels, sessions, servers, load, registrar, deps,
        retry: process.argv.includes("--retry"),
      });
    }
    if (process.env.NETCATTY_MOSH_COPY) {
      const host = JSON.parse(process.env.NETCATTY_CWD_FIXTURE)[0];
      query = new URLSearchParams({protocol:"ssh", ports:JSON.stringify([host.port,host.port])}).toString();
      await require("./mosh-copy-reference.cjs")({makeWindow, click, until, query, requests, host, getPeer:()=>peer});
      return;
    }
    if (process.argv.includes("--focus-row-menu")) {
      const held = [];
      let gated = true;
      const secondEndpoint = {
        push(auth) {
          if (gated) held.push(auth);
          else auth.accept();
        },
      };
      const ports = [await listen("ssh"), await listen("ssh", secondEndpoint)];
      query = new URLSearchParams({protocol:"ssh", ports:JSON.stringify(ports), focusRows:"1"}).toString();
      await require("./focus-row-menu-reference.cjs")({
        query, makeWindow, click, until, channels, held, getPeer:()=>peer,
        release() {
          gated = false;
          for (const auth of held) auth.accept();
        },
      });
      return;
    }
    if (process.argv.includes("--reconnect-state")) {
      await require("./reconnect-menu-reference.cjs")({listen,makeWindow,click,until,requests,channels});
      return;
    }
    for (const proto of ["ssh","telnet"]) {
      const ports=[await listen(proto),await listen(proto)];
      query=new URLSearchParams({protocol:proto,ports:JSON.stringify(ports)}).toString();
      const win=await makeWindow(query), read=expr=>win.webContents.executeJavaScript(expr);
      let id=await read("window.setup.open()");
      const sourceTab=()=>'document.querySelector(\'[data-tab-id="'+id+'"]\')';
      const connected=(w,id)=>until("terminal connected "+id,()=>w.webContents.executeJavaScript(
        'window.model.sessions.find(s=>s.id==='+JSON.stringify(id)+'&&s.status==="connected")'));
      await connected(win,id);
      if (process.argv.includes("--menu-keyboard")) {
        const channel = channels.at(-1);
        await until("startup before keyboard test", () => channel.text.includes("echo ORIGINAL"));
        const xid = win.getNativeWindowHandle().readUInt32LE(0).toString();
        execFileSync("xdotool", ["windowfocus", "--sync", xid]);
        const key = chord => execFileSync("xdotool", ["key", "--clearmodifiers", chord]);
        const type = text => execFileSync("xdotool", ["type", text]);
        const hasMenu = () => read('Boolean(document.querySelector("[role=menu]"))');
        const focused = label => until("focused menu item " + label, () => read(
          'document.activeElement?.getAttribute("role") === "menuitem" && document.activeElement.innerText.trim().split(/\\n/)[0] === ' + JSON.stringify(label)));
        async function dismiss() {
          key("Escape");
          await until("Escape closed the menu", async () => !await hasMenu());
        }
        await read('document.querySelector("textarea.xterm-helper-textarea").focus()');
        type("before");
        await until("terminal focus writes to socket", () => channel.text.endsWith("before"));
        const mark = channel.text.length;
        const pos = await read('(()=>{const r='+sourceTab() +'.getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()');
        execFileSync("xdotool", ["mousemove", "--window", xid, ...pos.map(String), "click", "3"]);
        await until("mouse opened menu panel", () => read('document.activeElement?.getAttribute("role")==="menu"'));
        for (const [chord, label] of [["Down", "Copy Tab"], ["End", "Close All"], ["Up", "Close"]]) {
          key(chord);
          await focused(label);
        }
        await dismiss();
        const tabFocus = await read("document.activeElement.tagName");
        assert(["BODY", "TEXTAREA"].includes(tabFocus));
        assert.equal(channel.text.slice(mark), "");
        if (tabFocus === "BODY") await click(win, 'document.querySelector(".xterm-screen")', "left");
        type("restored");
        await until("original terminal received input", () => channel.text.slice(mark) === "restored");
        await click(win, 'document.querySelector(".xterm-screen")', "right");
        await until("terminal canvas menu", hasMenu);
        key("Down");
        await focused("Paste");
        key("Down");
        await focused(proto === "ssh" ? "Upload clipboard image" : "Select All");
        await dismiss();
        const canvasFocus = await read("document.activeElement.tagName");
        assert(["BODY", "TEXTAREA"].includes(canvasFocus));
        assert.equal(channel.text.slice(mark), "restored");
        if (canvasFocus === "BODY") await click(win, 'document.querySelector(".xterm-screen")', "left");
        type("after");
        await until("original terminal regained focus", () => channel.text.slice(mark) === "restoredafter");
        await read(sourceTab() + '.querySelector("button").focus()');
        for (const chord of ["shift+F10", "Menu"]) {
          key(chord);
          await focused("Copy Tab");
          await dismiss();
          assert(await read(sourceTab() + '.querySelector("button") === document.activeElement'));
        }
        console.log(proto, "keyboard triggers, disabled rows and post-dismissal input verified", {tabFocus, canvasFocus});
        win.destroy();
        continue;
      }
      if(fs.existsSync(path.join(dir,"app.css"))) {
        await click(win, sourceTab(), "right");
        const rows=await until("computed remote menu rows",()=>read(`(()=>{
          const entries=[...document.querySelectorAll('[role="menuitem"]')];
          if(!entries.length) return null;
          return Object.fromEntries(entries.filter(e=>['Copy Tab','Copy Tab to New Window','Duplicate Session'].includes(e.textContent.trim()))
            .map(e=>{const r=e.getBoundingClientRect(),style=getComputedStyle(e);
              return [e.textContent.trim(),{width:r.width,height:r.height,font:style.fontSize}];}));
        })()`));
        assert.equal(Object.keys(rows).length,3);
        console.log(proto,"production CSS remote menu",rows);
        win.destroy();
        continue;
      }
      let original=channels.at(-1);
      await until("initial startup",()=>original.text.includes("echo ORIGINAL"));
      await read('window.setup.change("updated"); window.setup.track('+JSON.stringify(id)+',"/tmp/copied cwd")');
      async function clone(label,{double=false,newWindow=false,expected="UPDATED",reauth=false}={}) {
        const count=channels.length, before=await read("window.model.sessions.length");
        if(double) await click(win,sourceTab(),"left",true);
        else {
          await click(win,sourceTab(),"right");
          await click(win,'[...document.querySelectorAll(\'[role="menuitem"]\')].find(e=>e.textContent.trim()==='+JSON.stringify(label)+')',"left");
        }
        const owner=newWindow ? await until("peer window",()=>peer) : win;
        const model=await until("cloned session "+label,async()=>{
          const model=await owner.webContents.executeJavaScript("window.model");
          return model && model.sessions.length===(newWindow?1:before+1) && model.sessions.some(s=>s.id===model.active && s.id!==id) && model;
        });
        if(reauth) {
          const passwordInput=`[...document.querySelectorAll('input[type="password"]')].find(e=>e.getBoundingClientRect().width>0)`;
          await click(owner,passwordInput,"left");
          const debuggerApi=owner.webContents.debugger;
          await debuggerApi.sendCommand("Input.insertText",{text:"fixture-only"});
          for(const type of ["keyDown","keyUp"])
            await debuggerApi.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
        }
        const state=await connected(owner,model.active);
        const request=requests.findLast(r=>r.sessionId===state.id);
        assert(request);
        await until("new shell",()=>channels.length===count+1);
        const channel=channels.at(-1);
        if(expected) await until("updated startup "+label,()=>channel.text.includes("echo "+expected));
        const marker="REMOTE_INPUT_"+count;
        await owner.webContents.executeJavaScript('window.netcatty.writeToSession('+JSON.stringify(state.id)+','+JSON.stringify("echo "+marker+"\r")+')');
        await until("independent input",()=>channel.text.includes(marker));
        console.log(proto,label,{source:state.source===id,fresh:state.fresh===true,shared:channel.connection===original.connection,
          originalPort:channel.port===ports[0],username:channel.username,cwd:state.cwd,actualCwd:channel.text.includes("copied cwd")});
        if(!newWindow) assert.equal(model.order[model.order.indexOf(id)+1],state.id);
        return {state,request,channel};
      }
      const copy=await clone("Copy Tab");
      assert.equal(copy.channel.port,ports[0]);
      assert.equal(copy.channel.text.includes("copied cwd"),proto==="ssh");
      if(proto==="ssh") assert(copy.channel.text.indexOf("copied cwd")<copy.channel.text.indexOf("echo UPDATED"));
      assert.equal(copy.request.sourceSessionId===id,proto==="ssh");
      assert.equal(copy.request.singleChannelSsh,undefined);
      assert.equal(copy.channel.connection===original.connection,proto==="ssh");
      const fresh=await clone("Duplicate Session");
      assert.notEqual(fresh.channel.connection,original.connection);
      assert(fresh.state.fresh && !fresh.state.cwd);
      await read('window.setup.doubleClick("duplicate")');
      const dbl=await clone("double-click duplicate",{double:true});
      assert(dbl.state.fresh && !dbl.state.cwd);
      await read('window.setup.doubleClick("copy")');
      const dblCopy=await clone("double-click copy",{double:true});
      assert.equal(dblCopy.channel.connection===original.connection,proto==="ssh");
      await read('window.setup.doubleClick("disabled")');
      const count=channels.length,tabs=await read("window.model.sessions.length");
      await click(win,sourceTab(),"left",true);
      await delay(300);
      assert.equal(channels.length,count);
      assert.equal(await read("window.model.sessions.length"),tabs);
      const popup=await clone("Copy Tab to New Window",{newWindow:true});
      assert(!popup.state.cwd);
      assert.equal(popup.channel.connection===original.connection,proto==="ssh");
      assert(!popup.channel.text.includes("copied cwd"));
      peer.destroy(); peer=null;
      await click(win,sourceTab(),"left");
      win.focus();
      await read('document.querySelector("section[style*=block] .xterm-helper-textarea").focus()');
      for(const char of "SOURCE_STILL_LIVE")
        await win.webContents.debugger.sendCommand("Input.dispatchKeyEvent",{type:"char",text:char});
      await win.webContents.debugger.sendCommand("Input.dispatchKeyEvent",{type:"keyDown",key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      await until("physical input to original",()=>original.text.includes("SOURCE_STILL_LIVE"));
      await read('window.setup.change("edited")');
      const edited=await clone("Duplicate Session");
      assert.equal(edited.channel.port,ports[0]);
      if(proto==="ssh") {
        assert.equal(edited.channel.username,"other");
        const moved=await clone("Copy Tab");
        assert.equal(moved.request.sourceSessionId,id);
        assert.notEqual(moved.channel.connection,original.connection);
        assert.equal(moved.channel.username,"other");
        assert.equal(moved.channel.port,ports[0]);
      }
      if(proto==="telnet") {
        await read('window.setup.change("telnet-edited")');
        const editedTelnet=await clone("Copy Tab");
        assert.equal(editedTelnet.channel.port,ports[1]);
        await read('window.setup.change("deleted")');
        const deleted=await clone("Copy Tab",{expected:null});
        assert.equal(deleted.channel.port,ports[0]);
        assert(!deleted.channel.text.includes("echo UPDATED"));
      }
      if(proto==="ssh") {
        await read('window.setup.change("deleted")');
        const fallback=await read('window.model.sessions.find(s=>s.id==='+JSON.stringify(id)+').host');
        assert.equal(fallback.hostname,"127.0.0.1");
        assert.equal(fallback.username,"lab");
        assert.equal(fallback.port,ports[0]);
        assert.equal(fallback.startupCommand,undefined);
        assert.equal(fallback.password,undefined);
        const deleted=await clone("Copy Tab",{expected:null,reauth:true});
        assert.notEqual(deleted.channel.connection,original.connection);
        assert(!deleted.channel.text.includes("echo UPDATED"));
      }
      id=await read("window.setup.temporary()");
      await connected(win,id);
      original=channels.at(-1);
      await until("ephemeral startup",()=>original.text.includes("echo TEMPORARY"));
      const temporary=await clone("Copy Tab",{expected:"TEMPORARY"});
      assert(temporary.state.ephemeral);
      assert.equal(temporary.channel.connection===original.connection,proto==="ssh");
      const separate=await clone("Copy Tab to New Window",{newWindow:true,expected:null,reauth:proto==="ssh"});
      assert(separate.state.ephemeral);
      assert.equal(separate.state.host.startupCommand,undefined);
      assert.notEqual(separate.channel.connection,original.connection);
      assert(!separate.channel.text.includes("TEMPORARY"));
      peer.destroy(); peer=null;
      win.destroy();
    }
  } finally {
    terminal.cleanupAllSessions();
    servers.forEach(s=>s.close());
  }
}
if(process.versions.electron) exercise().then(()=>require("electron").app.exit(0)).catch(e=>{console.error(e);require("electron").app.exit(1);});
else run().catch(e=>{console.error(e);process.exitCode=1;});
