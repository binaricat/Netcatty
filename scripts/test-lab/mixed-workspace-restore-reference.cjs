// Exercises the release useSessionState and sessionRestoreStorage inside BrowserWindows with real shells.
const assert=require("node:assert/strict"), fs=require("node:fs"), path=require("node:path");

exports.testMixedWorkspace=async({makeWindow,click,until,dir})=>{
  let win=await makeWindow("mixed"), wsId, ids;
  const model=()=>win.webContents.executeJavaScript("window.mixed()");
  const button=label=>click(win,`[...document.querySelectorAll("button")].find(e=>e.textContent===${JSON.stringify(label)})`);
  await button("Temporary");
  await until("authenticated temporary SSH shell",async()=> (await model()).live[0]?.status==="connected");
  await button("Split");
  await until("two connected temporary SSH shells",async()=> {
    const {live}=await model();return live.length===2 && live.every(v=>v.status==="connected");
  });
  let m=await model();
  assert.equal(m.persisted?.sessions?.length||0,0);
  assert.equal(m.persisted?.workspaces?.length||0,0);
  await button("Add");
  const four=await until("two local shells and two SSH shells",async()=>{
    const m=await model();return m.live.length===4 && m.live.every(v=>v.status==="connected") && m.persisted?.sessions.length===2 && m;
  });
  wsId=four.ws.id;
  ids=four.persisted.sessions.map(s=>s.id);
  const tree=four.persisted.workspaces[0].root;
  assert.deepEqual(tree.children.map(n=>n.sessionId),ids);
  assert.deepEqual(tree.sizes,[.5,.5]);
  assert(!JSON.stringify(four.persisted).includes("nctclone"));
  assert(!JSON.stringify(four.persisted).includes("127.0.0.1"));
  await button("Focus temporary");
  await until("fallback focus",async()=>(await model()).persisted?.workspaces[0]?.focusedSessionId===ids[0]);
  await button("Focus saved");
  await until("retained focus",async()=>(await model()).persisted?.workspaces[0]?.focusedSessionId===ids[1]);
  win.close();
  win=await makeWindow("mixed-reopened");
  m=await until("two surviving restored local shells",async()=>{
    const m=await model();return m.active===wsId && m.live.length===2 && m.live.every(v=>v.status==="connected") && m;
  });
  assert.equal(m.ws.focusedSessionId,ids[1]);
  for(const [i,id] of ids.entries()){
    const web=win.webContents,file=path.join(dir,"mixed-local-"+i);
    await web.executeJavaScript(`document.querySelector('[data-sid="${id}"] .xterm-helper-textarea').focus()`);
    await web.debugger.sendCommand("Input.insertText",{text:"echo $$ > "+file});
    for(const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
    await until("local PTY input "+i,()=>fs.existsSync(file) && fs.readFileSync(file,"utf8").trim());
  }
  assert.notEqual(fs.readFileSync(path.join(dir,"mixed-local-0"),"utf8"),fs.readFileSync(path.join(dir,"mixed-local-1"),"utf8"));
  const pids=ids.map((_,i)=>Number(fs.readFileSync(path.join(dir,"mixed-local-"+i),"utf8")));
  for(const n of [1,0]){
    const web=win.webContents, sid=ids[n];
    const before=await model();
    assert.equal(before.live.length,n+1);
    await click(win,`document.querySelector('[data-sid="${sid}"] .xterm-screen')`, "right");
    const items=await until("real terminal context menu",()=>web.executeJavaScript(
      `(()=>{const items=[...document.querySelectorAll('[role="menu"] [role="menuitem"]')];
        if(!items.some(node=>node.textContent.startsWith("Close terminal")))return null;
        return items.map(node=>node.textContent);})()`));
    assert.equal(items.at(-1),n===1?"Close terminalCtrl+Shift+W":"Close terminal",items);
    assert(!items.includes("Disconnect"),items);
    await click(win,`[...document.querySelectorAll('[role="menuitem"]')].find(node=>node.textContent.startsWith("Close terminal"))`);
    await until("target Bash exits",()=>!fs.existsSync("/proc/"+pids[n]));
    await until("saved shell count "+n,async()=>{const m=await model();return m.live.length===n && m.persisted?.sessions.length===n;});
    if(n)assert(fs.existsSync("/proc/"+pids[0]),"other Bash remains alive");
    console.log("Workspace canvas",n+1,"sessions, last control",items.at(-1),"closed Bash",pids[n]);
  }
  assert.equal((await model()).persisted.workspaces[0].id,wsId);
  win.close();
  win=await makeWindow("mixed-empty");
  const empty=await model();
  assert.equal(empty.active,wsId);
  assert.equal(empty.ws.id,wsId);
  assert.deepEqual(empty.ws.root.children,[]);
  assert.deepEqual(empty.live,[]);
  win.destroy();
  console.log("Electron preserved both local PTYs, sanitized focus and split ratios, excluded temporary endpoints and restored the explicitly empty workspace.");
};
