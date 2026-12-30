const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");
const xdo = (...args) => execFileSync("xdotool",args.map(String),{encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
module.exports = async ({main,attach,until,pid,relaunch})=>{
 await until("Vault ready",()=>main("!!document.querySelector('[data-tab-id=vault]')"));
 await main("window.netcatty.openSettingsWindow()");
 const settings=await attach("#/settings");
 const settingsId=()=>xdo("search","--all","--onlyvisible","--pid",pid,"--name","^netcatty Settings$").split(/\s+/)[0];
 const mainId=xdo("search","--all","--onlyvisible","--pid",pid,"--name","Vault").split(/\s+/)[0];
 const xid=await until("Settings XID",settingsId);
 const el=(selector,label)=>`[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.innerText.trim()===${JSON.stringify(label)})`;
 const row=label=>`(${el("span",label)}).parentElement`;
 const dimensions=expr=>settings(`(() => {
   const {width, height} = (${expr}).getBoundingClientRect();
   return {width, height};
 })()`);
 async function click(expr){
   await settings(`(${expr})?.scrollIntoView({block:'center'})`);await delay(250);
   const point=await until("clickable "+expr,()=>settings(`(()=>{const r=(${expr})?.getBoundingClientRect();return r?.width>0&&[Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]})()`));
   xdo("windowfocus","--sync",xid);
   for(const type of ["mouseMoved","mousePressed","mouseReleased"]){
      await settings.send("Input.dispatchMouseEvent",{type,x:point[0],y:point[1],button:type==="mouseMoved"?"none":"left", clickCount:1});
   }
   await delay(130);
 }
 const qsInput="document.querySelector('input[placeholder=\"Search hosts or tabs\"]')";
 const read=(page)=>page("JSON.parse(localStorage.getItem('netcatty_custom_key_bindings_v1')||'{}')");
 const mainKey=async(key,shouldOpen)=>{
   xdo("windowfocus","--sync",mainId,"key","--clearmodifiers",key);await delay(420);
   assert.equal(await main("!!("+qsInput+")"),shouldOpen);
   if(shouldOpen){xdo("key","Escape");await until("Quick Switch closed",()=>main("!("+qsInput+")"));}
 };
 const shortcutsTab=el("[role=tab]","Shortcuts");
 await until("Shortcuts selected", async()=>{
   if(await settings("("+shortcutsTab+")?.getAttribute('aria-selected')==='true'"))return true;
   await click(shortcutsTab);
   return false;
 });
 await until("Quick Switch row mounted",()=>settings("!!("+el("span","Quick Switch")+")"));
 const quick=row("Quick Switch");
 if(process.env.NETCATTY_EXTRA_EDITOR==="1")return require("./settings-shortcut-extras-reference.cjs")({main,settings,attach,until,click,el,row,read,mainKey,xdo,xid,quick,delay,pid,dimensions});
 console.log("Reset to default", await dimensions(quick+".querySelector('button[aria-label=\"Reset to default\"]')"));
 console.log("Reset All", await dimensions(el("button","Reset All")));
 await click(quick+".querySelector('button[aria-label=\"Add shortcut\"]')");
 xdo("key","--clearmodifiers","ctrl+shift+F9");
 await until("added secondary recorded on disk",async()=>(JSON.stringify((await read(settings)).bindings?.["quick-switch"]?.extra)||"").includes("F9"));
 console.log("secondary save",JSON.stringify(await read(settings)));
 await mainKey("ctrl+shift+F9",true);
 await click(quick+".querySelector('button')");
 xdo("key","--clearmodifiers","ctrl+f");
 await until("primary recorded",async()=>(await read(main)).bindings?.["quick-switch"]?.pc==="Ctrl + F");
 const searchRow=await settings(row("Open Terminal Search")+".innerText");
 assert.match(searchRow,/Disabled/);
 console.log("after recording primary",searchRow);
 await mainKey("ctrl+f",true);
 await click(quick+".querySelector('button[aria-label=\"Reset to default\"]')");
 await until("row reset keeps the secondary",async()=>{
   const value=(await read(main)).bindings?.["quick-switch"];
   return !value?.pc && value?.extra?.[0]?.pc==="Ctrl + Shift + F9";
 });
 await mainKey("ctrl+shift+F9",true);
 console.log("single-row reset retained its secondary");
 await click(quick+".querySelector('button')");
 xdo("key","--clearmodifiers","ctrl+f");
 await until("primary re-recorded",async()=>(await read(main)).bindings?.["quick-switch"]?.pc==="Ctrl + F");
 const pickScheme=async (substring)=>{
   const trigger="document.querySelector('[data-state=active] [role=combobox]')";
   await click(trigger);
   await click("[...document.querySelectorAll('[role=option]')].find(n=>n.innerText.includes(" + JSON.stringify(substring) + "))");
   await until("scheme switched to " + substring,()=>settings("("+trigger+").innerText.includes("+JSON.stringify(substring)+")"));
 };
 await pickScheme("Mac");
 await click(quick+".querySelector('button[aria-label=\"Add shortcut\"]')");
 xdo("key","--clearmodifiers","ctrl+shift+F10");
 await until("Mac secondary persisted",async()=>(await read(main)).bindings?.["quick-switch"]?.extra?.some(e=>e.mac?.includes("F10")));
 await mainKey("ctrl+shift+F10",true);
 await click(quick+".querySelector('button')");
 xdo("key","--clearmodifiers","ctrl+shift+F11");
 await until("Mac primary persisted",async()=>(await read(main)).bindings?.["quick-switch"]?.mac?.includes("F11"));
 await click(quick+".querySelector('button[aria-label=\"Reset to default\"]')");
 await until("Mac row reset preserves PC primary and both schemes' extras",async()=>{
   const row=(await read(main)).bindings?.["quick-switch"];
   return !row?.mac && row?.pc === "Ctrl + F" && row.extra.some(e=>e.pc?.includes("F9")) && row.extra.some(e=>e.mac?.includes("F10"));
 });
 await click(el("button","Reset All"));
 await until("no custom chords on main or settings", async()=>[await read(main),await read(settings)].every(v=>!Object.keys(v.bindings??{}).length));
 await mainKey("ctrl+shift+F10",false);
 await mainKey("super+j",true);
 await pickScheme("PC");
 await mainKey("ctrl+shift+F9",false);await mainKey("ctrl+j",true);
 await main("window.netcatty.closeSettingsWindow()");
 await until("Settings closed",()=>{try{return !settingsId();}catch{return true;}});
 await main("window.netcatty.openSettingsWindow()");
 await until("Settings visible again",()=>{try{return Boolean(settingsId());}catch{return false;}});
 assert.deepEqual((await read(settings)).bindings,{});
 const restarted=await relaunch();
 await until("fresh Vault ready",()=>restarted.main("!!document.querySelector('[data-tab-id=vault]')"));
 assert.deepEqual((await read(restarted.main)).bindings,{});
 const newXid=xdo("search","--all","--onlyvisible","--pid",restarted.child.pid,"--name","Vault").split(/\s+/)[0];
 xdo("windowfocus","--sync",newXid,"key","--clearmodifiers","ctrl+shift+F9");
 await delay(320);
 assert.equal(await restarted.main("!!("+qsInput+")"),false);
 xdo("key","--clearmodifiers","ctrl+j");
 await until("default quick switch after full process restart",()=>restarted.main("!!("+qsInput+")"));
 console.log("Mac row retained both secondary chords and PC primary, Reset All cleared both schemes, new process used defaults.");
 console.log("Reset All removed primary and secondary in the open main window and after Settings reopened.");
};
