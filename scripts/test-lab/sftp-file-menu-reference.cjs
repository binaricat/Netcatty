// Exercise the production SFTP list and row menu in an actual Electron window.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {createRequire} = require("node:module");
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));

async function build() {
  const source=path.resolve(process.argv[2] || "../netcatty"), load=createRequire(path.join(source,"package.json"));
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"netcatty-sftp-menu-"));
  try {
    const {createServer}=await import(load.resolve("vite"));
    const tailwind=(await import(load.resolve("@tailwindcss/vite"))).default;
    const server=await createServer({root:source, configFile:false, plugins:[tailwind()],
      logLevel:"error", server:{middlewareMode:true,hmr:false}, optimizeDeps:{noDiscovery:true}});
    try {fs.writeFileSync(path.join(dir,"app.css"),(await server.transformRequest("/index.css?direct")).code);}
    finally {await server.close();}
    const transfer=process.argv.includes("--transfer");
    load("esbuild").buildSync({absWorkingDir:source,stdin:{contents:fs.readFileSync(
      path.join(__dirname,"fixtures",transfer?"sftp-transfer-reference.jsx":"sftp-file-menu-reference.jsx"),"utf8"),resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"iife",logLevel:"error",
      alias:{"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts")},
      define:{"process.env.NODE_ENV":'"production"'},outfile:path.join(dir,"renderer.js")});
    fs.writeFileSync(path.join(dir,"index.html"), '<meta charset="utf-8"><link rel="stylesheet" href="app.css"><div id="root"></div><script src="renderer.js"></script>');
    execFileSync(load("electron"),[__filename,dir,source,...(transfer?["--transfer"]:[])],{stdio:"inherit",timeout:40000});
  } finally {fs.rmSync(dir,{recursive:true,force:true});}
}

async function exercise() {
  const {app,BrowserWindow,ipcMain}=require("electron");
  const dir=process.argv[2];
  app.setPath("userData",path.join(dir,"profile"));
  await app.whenReady();
  const transfer=process.argv.includes("--transfer");
  const source=process.argv[3];
  const service=transfer?await require("./fixtures/sftp-transfer-service.cjs")(ipcMain,source,dir):null;
  const preload=path.join(dir,"preload.cjs");
  if(transfer) fs.writeFileSync(preload,`const {contextBridge,ipcRenderer}=require("electron");contextBridge.exposeInMainWorld("sftpFixture",{paths:()=>ipcRenderer.invoke("sftp-fixture-paths"),transfer:args=>ipcRenderer.invoke("sftp-fixture-transfer",args),navigate:(side,entry)=>ipcRenderer.invoke("sftp-fixture-navigate",side,entry)});`);
  const win=new BrowserWindow({width:920,height:650,show:true,webPreferences:transfer?{preload}:{}});

  const web=win.webContents;
  web.on("console-message",(_evt, level, message)=>{if(level>=3) console.error(message);});
  await win.loadFile(path.join(dir,"index.html"));
  async function until(expression) {
    const end=Date.now()+5000;
    do {const value=await web.executeJavaScript(expression); if(value) return value; await sleep(40);} while(Date.now()<end);
    throw new Error("Timed out on "+expression);
  }
  async function click(expression,button) {
    const pos=await until('(()=>{const n='+expression+';if(!n)return null;const r=n.getBoundingClientRect();return r.width && [Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]})()');
    for(const type of ["mouseMove","mouseDown","mouseUp"]) web.sendInputEvent({type,x:pos[0],y:pos[1],button,clickCount:1});
  }
  if(transfer) {
    try {
      async function doubleClick(row) {
        const [x,y]=await until('(()=>{const n='+row+';if(!n)return null;const r=n.getBoundingClientRect();return r.width && [Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]})()');
        for(const count of [1,2]) {
          for(const type of ["mouseDown","mouseUp"]) web.sendInputEvent({type,x,y,button:"left",clickCount:count});
        }
      }
      for(const [name,entry] of service.cases) {
        const row='document.querySelector(\'[data-entry-name="'+name+'"]\')';
        await doubleClick(row);
        const end=Date.now()+5000;
        while(!entry.received && Date.now()<end) await sleep(30);
        assert(entry.received,"no release transfer from "+name);
      }
      for(const side of ["left","right"]) {
        await doubleClick('document.querySelector(\'[data-side="'+side+'"] [data-entry-name="nested"]\')');
        const end=Date.now()+5000;
        while(!service.navigations.has(side) && Date.now()<end) await sleep(30);
        assert(service.navigations.has(side),"directory should open without transfer");
      }
    } finally {service.close();win.destroy();}
    return;
  }
  for(const filename of ["netcatty-copy-proof.txt","source folder"]) {
    const row='document.querySelector(\'[data-entry-name="'+filename+'"]\')';
    await click(row,"left");
    await click(row,"right");
    const open='Array.from(document.querySelectorAll(\'[role="menuitem"]\')).find(el=>el.textContent.trim().startsWith("Open"))';
    const data=await until('(()=>{const item='+open+';if(!item)return null; const icon=item.querySelector("svg"); const rect=item.getBoundingClientRect();return [item.textContent.trim(),icon?.getAttribute("class"),rect.height,getComputedStyle(item).fontSize]})()');
    assert(data[0].startsWith("Open")); assert.equal(data[2],32); assert.equal(data[3],"14px"); assert.match(data[1], filename.endsWith(".txt")?/external-link/:/folder/);
    if (process.env.NETCATTY_SFTP_MENU_KEYS === "1") {
      const xid = win.getNativeWindowHandle().readUInt32LE().toString();
      execFileSync("xdotool", ["windowfocus", "--sync", xid]);
      const key = chord => execFileSync("xdotool", ["key", "--clearmodifiers", chord]);
      key("Down");
      await until("document.activeElement === "+open);
      key("Escape");
      await until('!document.querySelector("[role=menu]")');
      assert.equal(await web.executeJavaScript("document.activeElement.tagName"), "BODY");
      await click(row, "right");
      await until("Boolean("+open+")");
      key("Down");
      await until("document.activeElement === "+open);
      key("Return");
    } else {
      await click(open,"left");
    }
    await until('document.body.dataset.opened === '+JSON.stringify(filename));
    console.log(filename,data);
  }
  win.destroy();
}
if(process.versions.electron) exercise().then(()=>require("electron").app.exit(0),err=>{console.error(err);require("electron").app.exit(1);});
else build().catch(err=>{console.error(err);process.exitCode=1;});
