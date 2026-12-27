// Exercise the pinned NotesManager renderer, X11 clipboard, and real save dialogs.
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createRequire } = require("node:module");


async function serve() {
  const source = path.resolve(process.argv[2] || process.env.NETCATTY_ELECTRON_ROOT || "../netcatty");
  const load = createRequire(path.join(source, "package.json"));
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-notes-"));
  try {
    const { createServer } = await import(load.resolve("vite"));
    const tailwind = (await import(load.resolve("@tailwindcss/vite"))).default;
    const vite = await createServer({ root: source, configFile: false, plugins: [tailwind()], logLevel: "error",
      server: { middlewareMode: true }, optimizeDeps: { noDiscovery: true } });
    try { fs.writeFileSync(path.join(dir,"release.css"), (await vite.transformRequest("/index.css?direct")).code); }
    finally { await vite.close(); }
    const sidebar = Boolean(process.env.NETCATTY_NOTES_MUTATIONS==="sidebar" || process.env.NETCATTY_NOTES_SIDEBAR || process.env.NETCATTY_NOTES_FAILURE_AUDIT);
    const seed = fs.readFileSync(path.join(__dirname,"note-export-seed.json"),"utf8");
    const component = (sidebar || process.env.NETCATTY_NOTES_MUTATIONS || process.env.NETCATTY_NOTES_CONCURRENT) ? `
      import {SidePanelNotesSlot} from "./components/terminalLayer/terminalLayerSidePanelSlots";
      import {useVaultState} from "./application/state/useVaultState";
      import {getNotesSnapshot,subscribeNotes} from "./application/state/notesStore";
      import {STORAGE_KEY_NOTES,STORAGE_KEY_NOTE_GROUPS,STORAGE_KEY_HOSTS,STORAGE_KEY_SNIPPETS}
        from "./infrastructure/config/storageKeys";
      if (localStorage.getItem(STORAGE_KEY_NOTES) == null) {
        localStorage.setItem(STORAGE_KEY_HOSTS,"[]");
        localStorage.setItem(STORAGE_KEY_SNIPPETS,"[]");
        localStorage.setItem(STORAGE_KEY_NOTES,JSON.stringify(${seed}));
        localStorage.setItem(STORAGE_KEY_NOTE_GROUPS,JSON.stringify(["Ops","Ops/Prod","Empty"]));
      }
      if (${Boolean(process.env.NETCATTY_NOTES_CONCURRENT)}) {
        window.delayedNotesEvents=0;
        window.addEventListener("storage", event => {
          if(window.delayRealStorageEvents && event.key===STORAGE_KEY_NOTES) {
            window.delayedNotesEvents++;
            event.stopImmediatePropagation();
          }
        }, true);
      }
      window.readNotes = () => JSON.parse(localStorage.getItem(STORAGE_KEY_NOTES));
      window.readGroups = () => JSON.parse(localStorage.getItem(STORAGE_KEY_NOTE_GROUPS));
      window.storedNote = () => JSON.parse(localStorage.getItem(STORAGE_KEY_NOTES)).find(n=>n.id==="a")?.content;
      window.changes = [];
      subscribeNotes(()=>window.changes.push({at:performance.now(),content:getNotesSnapshot().notes.find(n=>n.id==="a")?.content}));
      function Test() {
        const vault=useVaultState({syncConnectionLogTerminalData:false});
        const ctx={NotesManager, hosts:vault.hosts, notesOpenNoteByTab:new Map([["session",{noteId:"a",requestId:1}]])};
        if (${Boolean(process.env.NETCATTY_NOTES_MUTATIONS==="full" || process.env.NETCATTY_NOTES_CONCURRENT)}) return vault.isInitialized && <NotesManager displayMode="full" notes={vault.notes} noteGroups={vault.noteGroups} hosts={vault.hosts} onUpdateNotes={vault.updateNotes} onUpdateNoteGroups={vault.updateNoteGroups} openNoteId="a"/>;
        return vault.isInitialized && <SidePanelNotesSlot tabId="session" ctx={ctx} isVisible={true}/>;
      }` : `
      function Test(){
        const empty=location.hash==="#empty",[notes,change]=React.useState(empty?[]:${seed});
        const [groups,set]=React.useState(["Ops","Ops/Prod","Empty"]);
        return <NotesManager displayMode="full" notes={notes} noteGroups={groups} hosts={[]}
          onUpdateNotes={change} onUpdateNoteGroups={set} openNoteId={empty?null:"a"}/>;
      }`;
    const fixture = `
      import React from "react";
      import {createRoot} from "react-dom/client";
      import {NotesManager} from "./components/notes/NotesManager";
      import {I18nProvider} from "./application/i18n/I18nProvider";
      import {TooltipProvider} from "./components/ui/tooltip";
      ${process.env.NETCATTY_NOTES_FAILURE_AUDIT ? 'import {ToastProvider as FailureToast} from "./components/ui/toast";' : 'const FailureToast = React.Fragment;'}
      ${component}
      createRoot(document.getElementById("root")).render(<I18nProvider locale="en"><TooltipProvider><FailureToast>
        <div style={{position:"relative",height:"100vh",width:${sidebar?'"412px"':'"100%"'},display:"flex"}}>
          <Test/>
        </div></FailureToast></TooltipProvider></I18nProvider>);`;
    load("esbuild").buildSync({
      absWorkingDir: source, stdin: {contents:fixture,resolveDir:source,loader:"jsx"},
      jsx:"automatic",bundle:true,format:"esm",logLevel:"error",outfile:path.join(dir,"app.js"),
      alias: {"node:diagnostics_channel":path.join(source,"infrastructure/shims/nodeDiagnosticsChannel.ts"),
        "@netcatty/plugin-contract":path.join(source,"packages/plugin-contract/src/index.ts")},
      define: {"process.env.NODE_ENV": '"production"', "import.meta.env": "{}"},
      loader:{".scss":"empty",".svg":"dataurl",".png":"dataurl",".wasm":"dataurl",".ttf":"dataurl",".woff2":"dataurl",".woff":"dataurl"},
    });
    const html='<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="app.css"><link rel="stylesheet" href="release.css"></head><body><div id="root"></div><script type="module" src="app.js"></script></body></html>';
    fs.writeFileSync(path.join(dir,"index.html"),html);
    const child = spawn(load("electron"), [__filename, dir, source], { stdio: "inherit" });
    const code = await new Promise((resolve, reject) => { child.on("error", reject); child.on("exit", resolve); });
    assert.equal(code, 0);
  } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}

async function exercise() {
  const { app, BrowserWindow, ipcMain, protocol } = require("electron");
  const load = createRequire(path.join(process.argv[3], "package.json"));
  const {resolvePreloadPath,resolvePreloadWebPreferences} = load("./electron/preloadPath.cjs");
  const preload = resolvePreloadPath(path.join(process.argv[3], "electron"));
  protocol.registerSchemesAsPrivileged([{scheme:"app",privileges:{standard:true,secure:true,supportFetchAPI:true}}]);
  app.setPath("userData", path.join(process.argv[2], "profile"));
  app.on("window-all-closed", () => {});
  await app.whenReady();
  const contentTypes={"/index.html":"text/html","/app.js":"text/javascript","/app.css":"text/css","/release.css":"text/css"};
  protocol.handle("app", request=>{
    const resource=new URL(request.url).pathname;
    return contentTypes[resource] ? new Response(fs.readFileSync(path.join(process.argv[2],resource.slice(1))),{headers:{"Content-Type":contentTypes[resource]}}) : new Response(null,{status:404});
  });
  const {session}=require("electron");
  // Mirror the clipboard permission for the application origin in electron/main.cjs.
  session.defaultSession.setPermissionRequestHandler((_wc,p,cb)=>cb(["clipboard-sanitized-write","clipboard-read"].includes(p)));
  session.defaultSession.setPermissionCheckHandler((_wc,p)=>["clipboard-sanitized-write","clipboard-read"].includes(p));
  const {execFileSync}=require("node:child_process");
  const folder=path.join(process.argv[2],"downloads"); fs.mkdirSync(folder);app.setPath("downloads",folder);
  await require("node:util").promisify(require("node:child_process").execFile)("busctl",["--user","set-property","org.a11y.Bus","/org/a11y/bus","org.a11y.Status","IsEnabled","b","true"]);
  const win=new BrowserWindow({width:1180,height:740,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
  const web=win.webContents, pause=ms=>new Promise(r=>setTimeout(r,ms)), read=js=>web.executeJavaScript(js), seed=JSON.parse(fs.readFileSync(path.join(__dirname,"note-export-seed.json"))),reqs=[];

  web.session.on("will-download",(_evt,item)=>{const entry={name:item.getFilename()};reqs.push(entry);item.once("done",(_e,state)=>{entry.state=state;entry.file=item.getSavePath();});});
  async function wait(test,desc){for(let i=0;i<120;i++){const val=await test();if(val)return val;await pause(80)}throw Error(desc+" "+await read('document.body.innerText.slice(0,650)'));}
  const share=`document.querySelector('[aria-label="Export & Share"]')`;
  const byText=text=>`[...document.querySelectorAll('button,[role="menuitem"]')].find(e=>e.textContent.trim()===`+JSON.stringify(text)+')';
  async function click(js,button="left"){
    const pos=await wait(async()=>read('(()=>{const e='+js+';if(!e)return;const b=e.getBoundingClientRect(),x=Math.round(b.left+b.width/2),y=Math.round(b.top+b.height/2);return b.width&&e.contains(document.elementFromPoint(x,y))&&{x,y}})()'),js);
    for(const type of ["mouseMove","mouseDown","mouseUp"])web.sendInputEvent({type,...pos,button,clickCount:1});
  }
  const xd=(...args)=>execFileSync("xdotool",args,{encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
  async function exportFile(action,name,dest,cancel=false,overwrite=null){
    const i=reqs.length;await action();await wait(()=>reqs.length>i,"start "+name);assert.equal(reqs[i].name,name);
    const w=await wait(()=>{try{return xd("search","--onlyvisible","--name","^blob:app:").split(/\s+/)[0]}catch{}}, "Save dialog");
    const dialogTitle=xd("getwindowname",w);
    xd("windowfocus","--sync",w);
    await require("node:util").promisify(require("node:child_process").execFile)(
      "/usr/bin/python3",[path.join(__dirname,"note-export-chooser.py"),dialogTitle,name,path.join(folder,dest),cancel?"cancel":overwrite||"save"]);
    await wait(()=>reqs[i].state,"finish "+name);console.log(reqs[i]);assert.equal(reqs[i].state,cancel||overwrite==="decline"?"cancelled":"completed");
    if(!cancel&&overwrite!=="decline")assert.equal(reqs[i].file,path.join(folder,dest));win.focus();await pause(150);
  }
  try{
    await win.loadURL("app://netcatty/index.html");
    win.focus();
    const mainWindow=xd("search","--onlyvisible","--pid",String(process.pid),"--name",".*").split(/\s+/).at(-1);
    xd("windowfocus","--sync",mainWindow);
    if (process.env.NETCATTY_NOTES_CONCURRENT) {
      await require("./note-concurrent-reference.cjs")({
        scenario: process.env.NETCATTY_NOTES_CONCURRENT, BrowserWindow, win, preload,
        resolvePreloadWebPreferences, read, wait, byText, pause,
      });
      return;
    }
    if(process.env.NETCATTY_NOTES_MUTATIONS){
      let mode=process.env.NETCATTY_NOTES_MUTATIONS;
      const recordLog=what=>read(`({notes:window.readNotes(),groups:window.readGroups()})`).then(x=>{console.log(mode,what,x.notes.map(n=>[n.id,n.title,n.group]),x.groups);return x;});
      const dialog='document.querySelector(\'[role="dialog"]\')';
      async function dialogButton(label){await click('[...document.querySelectorAll(\'[role="dialog"] button\')].find(e=>e.textContent.trim()==='+JSON.stringify(label)+')');}
      const back='document.querySelector("button:has(svg.lucide-arrow-left)")';
      const note=id=>'document.querySelector(\'[data-note-id="'+id+'"]\')';
      const group=id=>'document.querySelector(\'[data-note-group-path="'+id+'"]\')';
      async function tree(){if(mode==="sidebar" && await read(back+'!=null')){await click(back);await wait(()=>read(back+'==null'),"sidebar tree");}}
      async function remove(target){await click(target,"right");await pause(180);await click(byText("Delete"));await wait(()=>read(dialog+'!=null'),"delete confirmation");}
      if(mode==="full") await click('document.querySelector(\'button[aria-label="Delete"]\')');
      else {await wait(()=>read(share+"!=null"),"initial sidebar detail");await tree();await remove(note("a"));}
      await wait(()=>read(dialog+'!=null'),"header confirmation");
      const focusedDialogControl = () => read(`(() => {
        const el = document.activeElement;
        return el?.closest('[role="dialog"]') && (el.getAttribute("aria-label") || el.textContent.trim());
      })()`);
      await wait(async()=>await focusedDialogControl()==="Cancel","safe initial delete focus");
      for (const [key,expected] of [["Tab","Delete"],["Tab","Close"],["Tab","Cancel"],["shift+Tab","Close"]]) {
        xd("key","--clearmodifiers",key);
        await wait(async()=>await focusedDialogControl()===expected,"dialog keyboard focus "+expected);
      }
      await dialogButton("Cancel");await wait(()=>read(dialog+'==null'),"cancel");
      assert.equal((await recordLog("cancel keeps all notes")).notes.length,3);
      await tree();await remove(note("c"));for(const type of ["keyDown","keyUp"])web.sendInputEvent({type,keyCode:"Escape"});
      await wait(()=>read(dialog+'==null'),"escape");
      assert.equal((await recordLog("row Escape")).notes.length,3);
      await remove(note("c"));await dialogButton("Delete");await wait(()=>read('window.readNotes().length===2'),"delete committed");
      const modeTrigger='document.querySelector("[data-note-mode-dropdown-trigger]")';
      if(mode==="full") {
        await click(modeTrigger);
        await click('document.querySelector(\'[data-note-mode-option="preview"]\')');
        await wait(()=>read(modeTrigger+'.textContent.includes("Reading Mode")'),"Reading Mode selected before creating");
      }
      await tree();await click('document.querySelector("aside button:has(>svg.lucide-file-text)")');
      await wait(()=>read('window.readNotes().length===3'),"new persisted");
      if(mode==="full") assert(await read(modeTrigger+'.textContent.includes("Reading Mode")'));
      const added=(await read('window.readNotes()')).find(n=>!["a","b"].includes(n.id));assert.match(added.id,/^[a-f\d-]{36}$/);assert.equal(added.title,"");assert.equal(added.content,"");
      await tree();await click(note("a"),"right");await pause(180);await click(byText("Copy"));
      await wait(()=>read('window.readNotes().length===4'),"copy persisted");
      const all=await read('window.readNotes()'), original=all.find(n=>n.id==="a"),copy=all.find(n=>n.title==="A:udit (Copy)");
      assert.match(copy.id,/^[a-f\d-]{36}$/);assert.equal(copy.content,original.content);assert.equal(copy.group,original.group);assert(copy.order>added.order);assert.equal(new Set(all.map(n=>n.id)).size,4);
      await tree();await remove(group("Ops"));await dialogButton("Cancel");await wait(()=>read(dialog+'==null'),"group cancel");
      assert((await read('window.readGroups()')).includes("Ops/Prod"));
      await remove(group("Ops"));await dialogButton("Delete");await wait(()=>read('!window.readGroups().includes("Ops")'),"removed subtree");
      const after=await recordLog("confirmed group removal");
      assert.equal(after.notes.length,4);assert(after.notes.every(n=>!n.group));assert.deepEqual(after.groups,["Empty"]);
      console.log(mode,"note/folder confirmation; cancel/Escape/confirm, new and copy unique UUID, preserved content/relative order, nested group delete kept every note.");
      return;
    }

    if (process.env.NETCATTY_NOTES_FAILURE_AUDIT) {
      await click('document.querySelector("[data-note-mode-dropdown-trigger]")');
      await click('document.querySelector(\'[data-note-mode-option="source"]\')');
      const editor = "document.querySelector('textarea')";
      async function focusSource(){
        await wait(async()=>{
          if(await read("document.activeElement===document.querySelector('textarea')")) return true;
          await click(editor);
        },"source mode receives focus");
      }
      await read(`(()=>{
        window.failNoteWrites=true; window.faultedWrites=0;
        const noteKey=Object.keys(localStorage).find(k=>localStorage.getItem(k).includes("A:udit"));
        if(!noteKey) throw Error("No seeded vault storage key");
        const original=Storage.prototype.setItem;
        Storage.prototype.setItem=function(key,value){
          if(key===noteKey && window.failNoteWrites){
            window.faultedWrites++;
            throw new DOMException("Isolated test storage failure","QuotaExceededError");
          }
          return original.call(this,key,value);
        };
      })()`);
      const body="After quota failure. ".repeat(90);
      await focusSource();
      for(const type of ["keyDown","keyUp"]) web.sendInputEvent({type,keyCode:"A",modifiers:["control"]});
      await wait(()=>read("document.activeElement.tagName==='TEXTAREA' && document.activeElement.selectionStart===0 && document.activeElement.selectionEnd===document.activeElement.value.length"),"textarea all selected");await web.insertText(body);
      await wait(()=>read('window.changes.some(x=>x.content==='+JSON.stringify(body)+')'),"real Vault publishes new unsaved draft");
      assert.equal(await read('window.storedNote()'),seed[0].content);
      assert.equal(await read(editor+'.value'),body);
      assert((await read("window.faultedWrites"))>0);
      console.log("Controlled Storage.setItem QuotaExceededError on real note key",await read("window.faultedWrites"), "OS browser storage kept old Markdown, live editor and vault published",body.length,"new characters");
      await wait(()=>read('document.body.innerText.includes("Notes could not be saved. Free some local storage space and try again.")'),"visible original save error");
      async function menu(action){await click(share);await click(byText(action))}
      await menu("Copy Markdown Source");
      const exec=require("node:util").promisify(require("node:child_process").execFile);
      await wait(async()=>{try{return (await exec("xclip",["-selection","clipboard","-o"],{timeout:1200})).stdout===body}catch{}},"draft held by X clipboard");
      await exportFile(()=>menu("Export as Markdown (.md)"),"A-udit.md","quota.md");
      assert.equal(fs.readFileSync(path.join(folder,"quota.md"),"utf8"),body);
      await exportFile(()=>menu("Export All as ZIP Archive"),"netcatty-notes-all.zip","quota.zip");
      execFileSync("python3",["-c",'import sys, zipfile; z=zipfile.ZipFile(sys.argv[1]); assert [z.read(n) for n in z.namelist()].count(sys.argv[2].encode())==1',path.join(folder,"quota.zip"),body]);
      assert.equal(await read('window.storedNote()'),seed[0].content);
      console.log("OS clipboard, GTK Markdown and ZIP each held exactly the new draft while disk held the old body.");
      await read('window.failNoteWrites=false');
      await focusSource();
      xd("key","--clearmodifiers","ctrl+End");await web.insertText("!");xd("key","--clearmodifiers","BackSpace");
      await wait(()=>read('window.storedNote()==='+JSON.stringify(body)),"same final Markdown persisted after capacity restored");
      console.log("Real user-input retry with identical final Markdown persisted after storage capacity restored.");
      return;
    }


    await click(share);
    await click(byText("Copy Markdown Source"));
    const execFile=require("node:util").promisify(require("node:child_process").execFile);
    const rawClipboard=await wait(async()=>{
      try{return (await execFile("xclip",["-selection","clipboard","-o"],{encoding:"buffer",timeout:1500})).stdout}catch{}
    },"X clipboard owner");
    assert.deepEqual(rawClipboard,Buffer.from(seed[0].content));
    await wait(()=>read('document.activeElement?.getAttribute("aria-label")==="Export & Share"'),"focus restored");console.log("Exact OS clipboard",Buffer.byteLength(seed[0].content),"bytes. Share regains focus.");
    function press(keyCode) {
      for (const type of ["keyDown","keyUp"]) web.sendInputEvent({type,keyCode});
    }
    press("Space");
    const focusedItem=()=>read('document.activeElement?.getAttribute("role")==="menuitem" && document.activeElement.textContent.trim()');
    await wait(async()=>await focusedItem()==="Export as Markdown (.md)", "first focused row");
    const dimensions=await read(`(()=>{const p=document.querySelector('[role="menu"]');return [p.offsetWidth,...[...p.querySelectorAll('[role="menuitem"]')].map(b=>[b.offsetWidth,b.offsetHeight])]})()`);
    assert.deepEqual(dimensions,[224,[222,32],[222,32],[222,32]]);
    console.log("Rendered share panel and rows in CSS pixels",dimensions);
    press("End");await wait(async()=>await focusedItem()==="Export All as ZIP Archive","last row");
    press("Down");await wait(async()=>await focusedItem()==="Export as Markdown (.md)","wrapped first row");
    press("Up");await wait(async()=>await focusedItem()==="Export All as ZIP Archive","wrapped last row");
    press("Home");await wait(async()=>await focusedItem()==="Export as Markdown (.md)","Home selects first");
    press("Escape");await wait(()=>read('document.activeElement?.getAttribute("aria-label")==="Export & Share"'),"restored trigger");
    press("Space");await wait(async()=>await focusedItem()==="Export as Markdown (.md)","share reopened");
    press("Tab");await wait(()=>read(`document.querySelector('[role="menu"]')==null`),"Tab dismissed share");
    async function menu(action){await click(share);await click(byText(action))}
    await exportFile(()=>menu("Export as Markdown (.md)"),"A-udit.md","renamed.md");assert.deepEqual(fs.readFileSync(path.join(folder,"renamed.md")),Buffer.from(seed[0].content));
    await exportFile(()=>menu("Export All as ZIP Archive"),"netcatty-notes-all.zip","all.zip");
    await exportFile(()=>menu("Export as Markdown (.md)"),"A-udit.md","absent.md",true);assert(!fs.existsSync(path.join(folder,"absent.md")));
    if (process.env.NETCATTY_NOTES_SIDEBAR) {
      await click('document.querySelector("button:has(svg.lucide-arrow-left)")');
      await wait(()=>read(`document.querySelector('[data-note-group-path="Ops"]') != null`),"back to sidebar tree");
    }
    await exportFile(async()=>{await click(`document.querySelector('[data-note-group-path="Ops"]')`,"right");await pause(220);await click(byText("Export Folder"))},"netcatty-notes-Ops.zip","group.zip");
    await exportFile(async()=>{await click(`document.querySelector('[data-note-group-path="Ops/Prod"]')`,"right");await pause(220);await click(byText("Export Folder"))},"netcatty-notes-Ops-Prod.zip","nested.zip");
    if (process.env.NETCATTY_NOTES_SIDEBAR) {
      execFileSync("python3",[path.join(__dirname,"note-export-check.py"),folder],{stdio:"inherit"});
      await click(`document.querySelector('[data-note-id="a"]')`);
      await click('document.querySelector("[data-note-mode-dropdown-trigger]")');
      await click('document.querySelector(\'[data-note-mode-option="source"]\')');
      const editor="document.querySelector('textarea')";
      async function typeDraft(text) {
        // Radix returns focus to its trigger after the mode menu closes. Enter
        // the source field once the OS has delivered that focus restoration.
        await wait(async()=>{
          if(await read("document.activeElement===document.querySelector('textarea')")) return true;
          await click(editor);
        },"source textarea received focus");
        for(const type of ["keyDown","keyUp"]) web.sendInputEvent({type,keyCode:"A",modifiers:["control"]});
        await wait(()=>read("document.activeElement.tagName==='TEXTAREA' && document.activeElement.selectionStart===0 && document.activeElement.selectionEnd===document.activeElement.value.length"),"all source text selected");
        await read("window.lastEditorInput=performance.now()");
        if (text) await web.insertText(text); else {
          xd("key","--clearmodifiers","BackSpace");
          await wait(()=>read('document.activeElement.value===""'),"empty textarea");
        }
        const pending=await read('({last:window.storedNote(), live:document.activeElement.value, tag:document.activeElement.tagName, at:window.lastEditorInput})');
        assert.notEqual(pending.last,text,JSON.stringify(pending));assert.equal(pending.live,text,JSON.stringify(pending));
      }
      async function shareDraft(text,action) {
        await typeDraft(text);
        await menu(action);
        const record=await wait(()=>read('window.changes.find(x=>x.content==='+JSON.stringify(text)+')'),"blur flushed draft");
        const elapsed=record.at-await read("window.lastEditorInput");assert(elapsed>=0&&elapsed<300,[action,elapsed]);
        console.log(action,"committed typed draft on blur in",elapsed.toFixed(1),"ms");
      }
      await shareDraft("pending copy","Copy Markdown Source");
      await wait(async()=>{
        try {
          return (await execFile("xclip",["-selection","clipboard","-o"],{timeout:1500})).stdout==="pending copy";
        } catch { return false; }
      },"X clipboard from the pending draft");
      await wait(()=>read('document.activeElement?.getAttribute("aria-label")==="Export & Share"'),"pending copy restored focus");
      await exportFile(()=>shareDraft("pending single","Export as Markdown (.md)"),"A-udit.md","draft.md");
      assert.equal(fs.readFileSync(path.join(folder,"draft.md"),"utf8"),"pending single");
      await exportFile(()=>shareDraft("pending all","Export All as ZIP Archive"),"netcatty-notes-all.zip","draft-all.zip");
      await typeDraft("pending group");
      await click('document.querySelector("button:has(svg.lucide-arrow-left)")');
      await exportFile(async()=>{await click(`document.querySelector('[data-note-group-path="Ops/Prod"]')`,"right");await pause(220);await click(byText("Export Folder"))},"netcatty-notes-Ops-Prod.zip","draft-group.zip");
      for(const [file,text,count] of [["draft-all.zip","pending all",3],["draft-group.zip","pending group",2]]) {
        execFileSync("python3",["-c","import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None and len(z.namelist())==int(sys.argv[3]) and z.read('Ops/Prod/A-udit.md')==sys.argv[2].encode()",path.join(folder,file),text,count.toString()]);
      }
      await click(`document.querySelector('[data-note-id="a"]')`);
      await exportFile(()=>shareDraft("","Export as Markdown (.md)"),"A-udit.md","cleared-draft.md");
      assert.equal(fs.readFileSync(path.join(folder,"cleared-draft.md")).length,0);
      await typeDraft("typed just before closing");
      const closed=new Promise(resolve=>win.once("closed",resolve));
      win.close();await closed;
      const fresh=new BrowserWindow({show:false,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
      try {
        await fresh.loadURL("app://netcatty/index.html");
        assert.equal(await fresh.webContents.executeJavaScript("window.storedNote()"),"typed just before closing");
        await fresh.webContents.executeJavaScript('localStorage.setItem("netcatty_notes_v1","[]")');
        await fresh.loadURL("app://netcatty/index.html");
        await wait(()=>fresh.webContents.executeJavaScript(`document.querySelector('button:has(svg.lucide-download)')?.disabled === true`),"empty sidebar export disabled");
        assert.equal(await fresh.webContents.executeJavaScript(`document.querySelector('[aria-label="Export & Share"]')`),null);
        console.log("Empty official terminal sidebar retains a disabled Export button.");
      } finally { fresh.destroy(); }
      console.log("Reopening the Electron window recovered the last edit after an immediate close.");
      console.log("Terminal sidebar shared the Markdown, clipboard, full ZIP and folder ZIP paths.");
      return;
    }
    await exportFile(async()=>{await click(`document.querySelector('[data-note-id="c"]')`,"right");await click(byText("Export Note"))},"空.md","empty.md");
    assert.equal(fs.readFileSync(path.join(folder,"empty.md")).length,0);
    fs.writeFileSync(path.join(folder,"existing.md"),"KEEP");
    await exportFile(()=>menu("Export as Markdown (.md)"),"A-udit.md","existing.md",false,"decline");
    assert.equal(fs.readFileSync(path.join(folder,"existing.md"),"utf8"),"KEEP");
    await exportFile(()=>menu("Export as Markdown (.md)"),"A-udit.md","existing.md",false,"accept");
    assert.deepEqual(fs.readFileSync(path.join(folder,"existing.md")),Buffer.from(seed[0].content));
    console.log("Declining Replace preserved the existing file. Accepting Replace saved exactly 20 bytes.");
    const group=`document.querySelector('[data-note-group-path="Empty"]')`;const n=reqs.length;await click(group,"right");await pause(220);await click(byText("Export Folder"));await pause(350);assert.equal(reqs.length,n);
    execFileSync("python3",[path.join(__dirname,"note-export-check.py"),folder],{stdio:"inherit"});
    await win.loadURL("app://netcatty/index.html?empty#empty");
    await wait(()=>read('document.body.innerText.includes("No notes yet")'),"empty notes view");
    assert.equal(await read(`document.querySelectorAll('[aria-label="Export & Share"],button:has(svg.lucide-download)').length`), 0);
    assert.equal(reqs.length,n);
    console.log("Empty group and empty vault started no download.");
  }finally{if(!win.isDestroyed())win.destroy();}
}
if (process.versions.electron) exercise().then(() => require("electron").app.exit(0), e => { console.error(e); require("electron").app.exit(1); });
else serve().catch(e => { console.error(e); process.exitCode = 1; });
