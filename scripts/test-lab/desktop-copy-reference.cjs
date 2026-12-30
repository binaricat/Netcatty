// Linux Electron remote-desktop copy reference; set NETCATTY_VNC_TEST_PASSWORD and optionally NETCATTY_VNC_TEST_PORT (15900).
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const net = require("node:net");
const {execFileSync} = require("node:child_process");
const {createRequire} = require("node:module");

const delay = ms => new Promise(resolve=>setTimeout(resolve,ms));

async function run() {
  const source=path.resolve(process.argv[2] || "../netcatty"), load=createRequire(path.join(source,"package.json"));
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-desktop-copy-"));
  try {
    if(process.argv.includes("--reconnect-state") || process.argv.includes("--rdp-live-copy")) {
      const {createServer}=await import(load.resolve("vite"));
      const tailwind=(await import(load.resolve("@tailwindcss/vite"))).default;
      const server=await createServer({root:source,configFile:false,plugins:[tailwind()],
        logLevel:"error",server:{middlewareMode:true,hmr:false},optimizeDeps:{noDiscovery:true}});
      try {fs.writeFileSync(path.join(dir,"app.css"),(await server.transformRequest("/index.css?direct")).code);}
      finally {await server.close();}
    }
    const layer=fs.readFileSync(path.join(source,"components/TerminalLayer.tsx"),"utf8");
    const first=layer.indexOf("  const sessionHostsMap = useMemo(");
    const last=layer.indexOf("  const resolvedSessionHostIds",first);
    assert(first>=0 && last>first,"reference TerminalLayer session host selection");
    const fixture=fs.readFileSync(path.join(__dirname,"fixtures/desktop-copy-reference.jsx"),"utf8")
      .replace("/* SESSION_HOSTS */",()=>layer.slice(first,last));
    load("esbuild").buildSync({absWorkingDir:source,stdin:{
      contents:fixture,
      resolveDir:source,loader:"tsx"}, jsx:"automatic",bundle:true,format:"esm",logLevel:"error",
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
    : new URL(request.url).pathname==="/ironrdp_web_bg.wasm"
    ? new Response(fs.readFileSync(path.join(source,"packages/netcatty-ironrdp-wasm/ironrdp_web_bg.wasm")),{headers:{"Content-Type":"application/wasm"}})
    : new URL(request.url).pathname==="/app.css"
    ? new Response(fs.readFileSync(path.join(dir,"app.css")),{headers:{"Content-Type":"text/css"}})
    : new Response('<!doctype html>'+ (fs.existsSync(path.join(dir,"app.css"))?'<link rel="stylesheet" href="app.css">':'') +'<style>header{position:relative;z-index:10} [data-tab-id]{min-width:75px;cursor:pointer}</style><div id="root"></div><script type="module" src="renderer.js"></script>',{headers:{"Content-Type":"text/html"}}));
  const {resolvePreloadPath,resolvePreloadWebPreferences}=load("./electron/preloadPath.cjs");
  const preload=resolvePreloadPath(path.join(source,"electron"));
  const backend=load("./electron/bridges/remoteDesktopBridge.cjs");
  const requests=[], stops=[], relays=[];
  const rdpCopy=process.argv.includes("--rdp-live-copy");
  const rdpLive=rdpCopy || (process.argv.includes("--reconnect-state") && !!process.env.NETCATTY_RDP_TEST_PORT);
  backend.registerHandlers({handle(name,handler){
    ipcMain.handle(name,(event,payload)=>{
      if (name==="netcatty:remote-desktop:start") requests.push({owner:event.sender.id,id:payload.sessionId,port:payload.port});
      if (name==="netcatty:remote-desktop:stop") stops.push(payload.sessionId);
      return handler(event,payload);
    });
  }},{registerOsHandlers:rdpLive});
  async function relay() {
    const connections=[];
    const server=net.createServer(client=>{
      const upstream=net.createConnection(Number(rdpLive ? process.env.NETCATTY_RDP_TEST_PORT : process.env.NETCATTY_VNC_TEST_PORT||15900),"127.0.0.1");
      const connection={closed:false,bytes:0};
      connections.push(connection);
      upstream.on("data",data=>{connection.bytes+=data.length;});
      client.on("close",()=>{connection.closed=true;upstream.destroy();});
      upstream.on("close",()=>client.destroy());
      client.on("error",()=>{});upstream.on("error",()=>{});
      client.pipe(upstream).pipe(client);
    });
    await new Promise((resolve,reject)=>server.once("error",reject).listen(0,"127.0.0.1",resolve));
    const result={server,connections,port:server.address().port};
    relays.push(result);
    return result;
  }
  async function until(label,fn) {
    const deadline=Date.now()+11000;
    while(Date.now()<deadline) {const value=await fn(); if(value) return value; await delay(40);}
    throw Error("Timed out "+label+"; requests="+JSON.stringify(requests)+"; connections="+JSON.stringify(relays.map(r=>r.connections)));
  }
  async function makeWindow(query) {
    const win=new BrowserWindow({width:1100,height:700,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
    win.webContents.debugger.attach("1.3");
    win.webContents.on("console-message",e=>{if(e.level==="error") console.error(e.message);});
    await win.loadURL("app://netcatty/index.html?"+query);
    await until("renderer ready",()=>win.webContents.executeJavaScript("Boolean(window.setup)"));
    return win;
  }
  let query, peer, catalog;
  ipcMain.handle("netcatty:window:openSession",async(event,payload)=>{
    peer=await makeWindow(query+"&peer");
    await until("peer ready",()=>peer.webContents.executeJavaScript("Boolean(window.peerReady)"));
    await peer.webContents.executeJavaScript("window.setup.catalog("+JSON.stringify(catalog)+")");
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
  const password=rdpLive ? process.env.NETCATTY_RDP_TEST_PASSWORD : process.env.NETCATTY_VNC_TEST_PASSWORD;
  assert(password,"Set the loopback desktop fixture password in NETCATTY_VNC_TEST_PASSWORD or NETCATTY_RDP_TEST_PASSWORD.");
  try {
    const [a,b]=await Promise.all([relay(),relay()]);
    const reconnect = process.argv.includes("--reconnect-state");
    for(const kind of rdpCopy ? ["rdp"] : reconnect ? [rdpLive?"rdp":"vnc"] : ["vnc","rdp"]) {
      for(const companion of [false,true]) {
        query=kind+"-"+(companion?"companion":"standalone")+(rdpLive?"&liveRdp":"");
        const win=await makeWindow(query),read=expr=>win.webContents.executeJavaScript(expr);
        const configKey=kind+"Config";
        const makeCatalog=port=>[{id:"saved-host",protocol:companion?"ssh":kind,hostname:"127.0.0.1",label:"Desktop",tags:[],
          os:"linux",username:rdpLive?process.env.NETCATTY_RDP_TEST_USER:"lab",password,port:companion?22:a.port,
          [configKey]:{port,enabled:true,tunnelViaHostSsh:false,useHostCredentials:true,viewOnly:false,ignoreCertErrors:rdpLive}}];
        const publish=async value=>{
          catalog=value;
          await read("window.setup.catalog("+JSON.stringify(catalog)+")");
        };
        await publish(makeCatalog(a.port));
        const id=await read('window.setup.open('+JSON.stringify(kind)+')');
        const state=(w,id)=>w.webContents.executeJavaScript('window.setup.snapshot().sessions.find(s=>s.id==='+JSON.stringify(id)+')');
        const original=await state(win,id);
        assert(original.hasConfig && original.companion===companion);
        assert.equal(original.actualPort,a.port);
        const vncParent=kind==="vnc";
        async function live(w,sid,relay,offset=0) {
          if(!vncParent && !rdpLive)return;
          await until(kind+" "+sid+" connected",async()=>(await state(w,sid))?.status==="connected");
          assert(requests.some(r=>r.owner===w.webContents.id && r.id.startsWith(sid+":") && r.port===relay.port));
          return until("desktop peer sends protocol data",()=>relay.connections.slice(offset).find(wire=>!wire.closed && wire.bytes>20));
        }
        const sourceWire=await live(win,id,a);

        const tab=sid=>'document.querySelector(\'[data-tab-id="'+sid+'"]\')';
        const menu=label=>'[...document.querySelectorAll(\'[role="menuitem"]\')].find(e=>e.textContent.trim()==='+JSON.stringify(label)+')';
        async function choose(label,source=id) {
          await click(win,tab(source),"right");
          await click(win,menu(label),"left");
        }
        if (reconnect) {
          const before=requests.length, wires=a.connections.length;
          await choose("Reconnect");
          await delay(400);
          assert.equal(requests.length,before);
          assert.equal(a.connections.length,wires);
          assert(!sourceWire.closed);
          const button=`document.querySelector('button[aria-label="Reconnect"]')`;
          await click(win,button,"left");
          await until("unique replacement desktop connection",()=>a.connections.length===wires+1 && sourceWire.closed);
          await live(win,id,a);
          assert.equal(requests.length,before+1);
          console.log(rdpLive?"xrdp":"TigerVNC",companion?"companion":"standalone",
            "tab menu kept its original socket; desktop toolbar closed it and opened exactly one replacement.");
          win.destroy();
          continue;
        }
        await publish(makeCatalog(b.port));
        async function clone(label,double) {
          const before=await read("window.setup.snapshot()"), offset=b.connections.length;
          if(double) {
            await read('window.setup.double('+JSON.stringify(double)+')');
            await click(win,tab(id),"left",true);
          } else await choose(label);
          const popup=label==="Copy Tab to New Window";
          const owner=popup?await until("peer created",()=>peer):win;
          const model=await until("unique new tab",async()=>{
            const model=await owner.webContents.executeJavaScript("window.setup.snapshot()");
            return model.active && !before.sessions.some(s=>s.id===model.active) && model.sessions.some(s=>s.id===model.active) ? model : null;
          });
          const copy=model.sessions.find(s=>s.id===model.active);
          assert.equal(copy.savedPort,a.port);
          assert.equal(copy.actualPort,b.port);
          assert(!copy.hasConfig && !copy.companion && !copy.tunnel && !copy.source);
          assert.equal(copy.fresh,label==="Duplicate Session" || double==="duplicate");
          const wire=await live(owner,copy.id,b,offset);
          if(vncParent || rdpCopy) assert(!sourceWire.closed);
          return {owner,copy,wire};
        }
        const first=await clone("Copy Tab"),second=await clone("Duplicate Session");
        const third=await clone(null,"copy"),fourth=await clone(null,"duplicate");
        const count=(await read("window.setup.snapshot()")).sessions.length;
        await read('window.setup.double("disabled")'); await click(win,tab(id),"left",true); await delay(100);
        assert.equal((await read("window.setup.snapshot()")).sessions.length,count);
        const popup=await clone("Copy Tab to New Window");
        let popupDisplay;
        async function remoteKey(target, key, session) {
          const fixture = process.env.NETCATTY_RDP_FIXTURE;
          assert(fixture, "Use the disposable xrdp driver to check input at the remote X server");
          const remote = command => execFileSync("docker", ["exec", fixture, "sh", "-c", command], {encoding:"utf8"});
          const displays = () => remote("cd /home/copyfixture && grep -ls '^READY$' events.* || true")
            .trim().split("\n").filter(Boolean);
          const before = new Set(displays());
          target.focus();
          if (session) await click(target, tab(session), "left");
          const canvas = "Array.from(document.querySelectorAll('canvas')).find(e => e.getBoundingClientRect().width > 0)";
          // The lab's xrdp login dialog has a large confirmation button.
          await click(target, canvas, "left");
          const xid = String(target.getNativeWindowHandle().readUInt32LE());
          execFileSync("xdotool", ["windowfocus", "--sync", xid]);
          execFileSync("xdotool", ["key", "--clearmodifiers", "Return"]);
          const receiver = await until("authenticated xrdp Xorg receiver", () => displays().find(file => !before.has(file)));
          const display = receiver.slice("events.".length);
          execFileSync("xdotool", ["key", "--clearmodifiers", key]);
          const expected = key + " " + display;
          await until("received " + expected, () => remote("cat /home/copyfixture/events.*").split("\n").includes(expected));
          return display;
        }
        if (rdpCopy) popupDisplay=await remoteKey(popup.owner,"a");
        peer.destroy(); peer=null;
        if(vncParent || rdpCopy) await until("peer socket closed",()=>popup.wire.closed);
        if (rdpCopy) {
          const sourceDisplay=await remoteKey(win,"b",id);
          assert.notEqual(popupDisplay,sourceDisplay);
          console.log("xrdp input verified on popup",popupDisplay,"and source",sourceDisplay);
        }
        await choose("Close",first.copy.id);
        await until("first same-window copied tab closed",async()=>!(await state(win,first.copy.id)));
        if(vncParent || rdpCopy) {
          await until("closed tab released its own desktop socket",()=>first.wire.closed);
          assert([sourceWire,second.wire,third.wire,fourth.wire].every(socket=>!socket.closed));
        }
        console.log(kind,companion?"companion":"standalone","copy, duplicate, double click copy/duplicate/disabled and new window checked;",
          vncParent?"real source and four independent TigerVNC sockets, selective close":rdpCopy ? "real IronRDP WASM connections, independent xrdp displays and selective close":"RDP menu/clone/port model (no RDP dial)");
        win.destroy();
      }
    }
  } finally {for(const r of relays) r.server.close();}
}
if(process.versions.electron)exercise().then(()=>require("electron").app.exit(0)).catch(e=>{console.error(e);require("electron").app.exit(1);});
else run().catch(e=>{console.error(e);process.exitCode=1;});
