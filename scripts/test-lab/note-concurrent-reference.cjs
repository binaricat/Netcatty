// Both BrowserWindows share one real Chromium profile and mount the pinned
// NotesManager/useVaultState. Only late-* holds the receiver's StorageEvent.
const assert = require("node:assert/strict");
module.exports = async function run({scenario, BrowserWindow, win, preload,
  resolvePreloadWebPreferences, read, wait, byText, pause}) {
  assert(["observed-note","late-note","observed-group","late-group"].includes(scenario));
  const group=scenario.includes("group"),late=scenario.includes("late");
  const first=win.webContents;
  const writer=new BrowserWindow({width:1180,height:740,show:true,webPreferences:{preload,...resolvePreloadWebPreferences(preload)}});
  try {
    async function pick(contents,selector,right=false){
      const point=await wait(()=>contents.executeJavaScript(`(()=>{
        const n=${selector};if(!n)return; const b=n.getBoundingClientRect();
        const x=Math.round(b.left+b.width/2),y=Math.round(b.top+b.height/2);
        if(n.contains(document.elementFromPoint(x,y)))return {x,y};
      })()`),selector);
      for (const type of ["mouseMove","mouseDown","mouseUp"])contents.sendInputEvent({type,...point,button:right?"right":"left",clickCount:1});
    }
    await writer.loadURL("app://netcatty/index.html");
    await wait(()=>writer.webContents.executeJavaScript('!!document.querySelector(\'[aria-label="Export & Share"]\')'),"both actual renderers ready");
    win.focus();
    if(group){
      await pick(first,`document.querySelector('[data-note-group-path="Ops"]')`,true);
      await pause(200);await pick(first,byText("Delete"));
    } else {
      await pick(first,`document.querySelector('[aria-label="Delete"]')`);
    }
    await wait(()=>read('!!document.querySelector(\'[role="dialog"]\')'),"opened confirmation");
    await read("window.delayRealStorageEvents="+late);
    writer.focus();
    const other=writer.webContents;
    const body="changed in a second official renderer";
    await pick(other,'document.querySelector("[data-note-mode-dropdown-trigger]")');
    await pick(other,`document.querySelector('[data-note-mode-option="source"]')`);
    await wait(async()=>{
      if(await other.executeJavaScript('document.activeElement.tagName==="TEXTAREA"'))return true;
      await pick(other,'document.querySelector("textarea")');
    },"typed source in another renderer");
    for(const type of ["keyDown","keyUp"])other.sendInputEvent({type,keyCode:"A",modifiers:["control"]});
    await wait(()=>other.executeJavaScript('document.activeElement.selectionStart===0 && document.activeElement.selectionEnd===document.activeElement.value.length'),"all selected");
    await other.insertText(body);
    await wait(()=>other.executeJavaScript("window.storedNote()==="+JSON.stringify(body)),"second renderer saved its body");
    if(group){
      await pick(other,`document.querySelector('[data-note-id="a"]')`,true);
      await pause(200);await pick(other,byText("Copy"));
      await wait(()=>other.executeJavaScript("window.readNotes().length===4"),"second renderer saved new nested note");
    }
    if(late) {
      await wait(()=>read("window.delayedNotesEvents>0"),"real StorageEvent held before Vault handler");
      assert.equal(await read("window.changes.some(v=>v.content==="+JSON.stringify(body)+")"),false);
    } else {
      await wait(()=>read("window.changes.some(v=>v.content==="+JSON.stringify(body)+")"),"first Vault actually observed other edit");
      if(group) await wait(()=>read('!![...document.querySelectorAll("[data-note-id]")].find(n=>n.innerText.includes("(Copy)"))'),"first tree rendered new nested row");
    }
    win.focus();
    await pick(first,'[...document.querySelectorAll(\'[role="dialog"] button\')].find(n=>n.textContent.trim()==="Delete")');
    await wait(()=>read('!document.querySelector(\'[role="dialog"]\')'),"closed");
    await pause(250);
    const after=await read("window.readNotes()"),groups=await read("window.readGroups()");
    console.log("TWO RENDERERS",scenario,JSON.stringify(after.map(n=>({id:n.id,title:n.title,group:n.group,content:n.content}))),groups);
    if(!group) assert.equal(after.some(n=>n.id==="a"&&n.content===body),late);
    else {
      assert(!groups.includes("Ops"));assert.equal(after.length,late?5:4);
      const conflict=after.find(n=>n.title.endsWith("(conflict copy)"));
      if(late){
        assert.equal(conflict?.content,body);
        assert.equal(conflict?.group,"Ops/Prod");
        const original=after.find(n=>n.id==="a");
        assert.notEqual(original.content,body);
        assert.equal(original.group,undefined);
        assert.equal(after.find(n=>n.title==="A:udit (Copy)").group,"Ops/Prod");
      } else {
        assert(after.every(n=>!n.group));
        assert.equal(after.find(n=>n.id==="a").content,body);
      }
      assert(after.some(n=>n.title.includes("(Copy)") && n.content===body));
    }
  }finally{writer.destroy()}
};
