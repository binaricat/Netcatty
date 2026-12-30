// Run remote-copy-reference.cjs --focus-row-menu against the Electron baseline.
const assert = require("node:assert/strict");
module.exports = async function({query,makeWindow,click,until,channels,getPeer,held,release}) {
  const win = await makeWindow(query);
  const read = expr => win.webContents.executeJavaScript(expr);
  const workspace = await read("window.setup.openWorkspace()");
  const activate = () => read("window.setup.activate("+JSON.stringify(workspace)+")");
  const model = () => read("window.model");
  const row = sid => `document.querySelector('[data-workspace-focus-session-id="${sid}"]')`;
  const items = "[...document.querySelectorAll('[role=menuitem]')]";
  const item = name => `${items}.find(e=>e.firstChild.textContent.trim()===${JSON.stringify(name)})`;
  const current = m => m.workspaces.find(w=>w.id===workspace);
  const key = async keyCode => {
    win.webContents.sendInputEvent({type:"keyDown",keyCode});
    win.webContents.sendInputEvent({type:"keyUp",keyCode});
  };
  await until("new workspace", async()=>current(await model()));
  const [selected,target] = (await model()).sessions.map(s=>s.id);
  const shell = async sid => until("SSH shell "+sid,async()=>(await model()).sessions.find(s=>s.id===sid)?.status==="connected");
  async function menu(sid=target) {
    await click(win,row(sid),"right");
    await until("target row menu",()=>read(item("Reconnect")+"!==undefined"));
  }
  const choose = name => click(win,item(name),"left");
  try {
    await shell(selected);

    await until("initial selected pane",async()=>current(await model()).focusedSessionId===selected);
    await menu();
    const rowStyle = await read("(()=>{const row="+row(target)+", label=row.children[1].firstElementChild, sub=label.nextElementSibling; return {rowHeight:row.getBoundingClientRect().height,avatarWidth:row.firstElementChild.getBoundingClientRect().width,titleLine:getComputedStyle(label).lineHeight,subtitleLine:getComputedStyle(sub).lineHeight,address:sub.textContent}})()");
    assert.equal(rowStyle.rowHeight,46);
    assert.equal(rowStyle.avatarWidth,24);
    assert.equal(rowStyle.titleLine,"16px");
    assert.equal(rowStyle.subtitleLine,"16px");
    console.log("Electron focus row dimensions",rowStyle);
    const labels = await read(items+".map(e=>e.firstChild.textContent.trim())");
    assert.equal(await read(item("Close")+".textContent.trim()"),"CloseF7");
    assert.deepEqual(labels,["Copy Tab","Copy Tab to New Window","Duplicate Session","Detach from workspace","Rename","Reconnect","Close"]);
    assert.equal(current(await model()).focusedSessionId,target);
    await until("second SSH authentication held",()=>held.length===1);
    assert.equal(await read(item("Reconnect")+".hasAttribute('data-disabled')"),true);
    await choose("Reconnect"); assert.equal(held.length,1);
    release();
    await shell(target);
    await until("open row menu enabled after real handshake",()=>read("!"+item("Reconnect")+".hasAttribute('data-disabled')"));
    await key("Escape"); assert.equal(current(await model()).focusedSessionId,target);
    await until("first menu closed",()=>read("!document.querySelector('[role=menu]')"));
    for (const [sid,code] of [[selected,"Space"],[target,"Return"]]) {
      await read(row(sid)+".focus()");
      await key(code);
      await until("focused row selected by "+code,async()=>current(await model()).focusedSessionId===sid);
    }
    await menu(); await choose("Rename");
    const editor = row(target)+".querySelector('input')";
    await until("target row contains inline editor",()=>read("Boolean("+editor+")"));
    console.log("Menu rename initially focused",await read("document.activeElement.tagName"));
    await click(win,editor,"left");
    for (const type of ["keyDown","keyUp"]) win.webContents.sendInputEvent({type,keyCode:"A",modifiers:["control"]});
    await win.webContents.insertText("Renamed background");
    await key("Enter");
    await until("renamed only background pane",async()=>(await model()).sessions.find(s=>s.id===target)?.name==="Renamed background");
    await click(win,row(target)+".children[1].firstElementChild","left",true);
    await until("title double click entered rename",()=>read("document.activeElement==="+editor));
    await win.webContents.insertText("Discarded");
    await key("Escape");
    await until("Escape cancelled local rename",()=>read("!"+editor));
    assert.equal((await model()).sessions.find(s=>s.id===target).name,"Renamed background");
    await click(win,row(target)+".children[1].firstElementChild","left",true);
    await until("second inline edit",()=>read("document.activeElement==="+editor));
    await win.webContents.insertText("  Blurred name  ");
    await click(win,row(selected),"left");
    await until("blur committed only the edited label",async()=>(await model()).sessions.find(s=>s.id===target)?.name==="Blurred name");
    const expectedPort=(await model()).sessions.find(s=>s.id===target).host.port;
    for (const label of ["Copy Tab","Duplicate Session","Copy Tab to New Window"]) {
      await activate(); await menu(); await choose(label);
      const popup=label==="Copy Tab to New Window";
      await until("created "+label,async()=>popup ? !!getPeer() : (await model()).active!==workspace);
      const owner=popup?getPeer():win;
      if(label==="Duplicate Session") {
        const input=`[...document.querySelectorAll('input[type="password"]')].find(e=>e.getBoundingClientRect().width>0)`;
        await until("new SSH shell or fresh credential prompt",async()=>{
          const m=await model();
          return m.sessions.find(s=>s.id===m.active)?.status==="connected" || read("Boolean("+input+")");
        });
        if(await read("Boolean("+input+")")) {
          await click(win,input,"left"); await win.webContents.insertText("fixture-only"); await key("Return");
        }
      }
      await until("copied real SSH shell",async()=>{
        const m=await owner.webContents.executeJavaScript("window.model");
        const s=m.sessions.find(s=>s.id===m.active);
        return s && s.status==="connected" && s.host.port===expectedPort;
      });
      const m=await owner.webContents.executeJavaScript("window.model");
      const copy=m.sessions.find(s=>s.id===m.active);
      assert(!copy.workspace && copy.id!==selected && copy.id!==target);
      assert.equal(current(await model()).focusedSessionId,target);
      if(popup)owner.destroy(); else assert(m.order.indexOf(copy.id)<m.order.indexOf(workspace));
    }
    await activate(); await menu();
    const before=channels.length;
    await choose("Reconnect");
    await until("background pane alone restarted",()=>channels.length===before+1);
    assert.equal(channels.at(-1).port,expectedPort); assert.equal(current(await model()).focusedSessionId,target);
    await menu(); await choose("Detach from workspace");
    await until("same target detached",async()=>!(await model()).sessions.find(s=>s.id===target)?.workspace);
    assert.equal(current(await model()).focusedSessionId,selected);
    await activate();
    await menu(selected);
    assert.equal(await read(item("Close")+".textContent.trim()"),"Close");
    await choose("Close");
    await until("only the final pane closed",async()=>{
      const m=await model();
      return !m.sessions.some(s=>s.id===selected) && !!m.sessions.find(s=>s.id===target) && !!current(m);
    });
    console.log("Opening a background focus-row menu selected it; Escape retained that selection; rename, both copy variants, popup, reconnect and detach used the right-clicked SSH pane.");
  } finally {win.destroy();}
};
