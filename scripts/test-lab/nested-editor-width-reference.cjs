const assert = require('node:assert/strict');
const {setTimeout:delay} = require('node:timers/promises');
module.exports = async (v,until,pid) => {
 const q = sel=>"document.querySelector("+JSON.stringify(sel)+")";
 const key = "netcatty_vault_host_panel_width_v1";
 await until("main mounted",()=>v("!!"+q('[data-tab-id=vault]')));
 const hosts = [{id:"ssh",label:"SSH settings",hostname:"localhost",username:"test",tags:[],protocol:"ssh",os:"linux",port:22}];
 await v("localStorage.setItem('netcatty_hosts_v1',"+JSON.stringify(JSON.stringify(hosts))+");localStorage.removeItem("+JSON.stringify(key)+");location.reload();true");
 async function click(exp,mouse='left') {
   await until("mounted "+exp,()=>v("!!("+exp+")"));
   await v("("+exp+").scrollIntoView({block:'center',inline:'nearest'});true");
   await delay(230);
   const p=await until("clickable "+exp,()=>v("(()=>{const e="+exp+";const r=e.getBoundingClientRect();const x=r.x+r.width/2,y=r.y+r.height/2;return r.width&&r.height&&e.contains(document.elementFromPoint(x,y))&&{x,y}})()"));
   await v.send("Input.dispatchMouseEvent",{type:"mouseMoved",...p});
   await v.send("Input.dispatchMouseEvent",{type:"mousePressed",...p,button:mouse,buttons:mouse==="right"?2:1,clickCount:1});
   await v.send("Input.dispatchMouseEvent",{type:"mouseReleased",...p,button:mouse,buttons:0,clickCount:1});
   await delay(250);
 }
 let p=q('[data-section="host-details-panel"]');
 const byText=(sel,text)=>"[...document.querySelectorAll("+JSON.stringify(sel)+")].find(e=>e.textContent.trim()==="+JSON.stringify(text)+")";
 await click(q('[data-host-id=ssh]'),"right");
 await click(byText('[role=menuitem]','Edit'));
 await until("parent",()=>v("!!"+p));
 const handle=q('[role=separator][aria-label="Resize panel width"]');
 const parent=handle+".parentElement";
 const width=()=>v(parent+".getBoundingClientRect().width");
 const stored=()=>v("localStorage.getItem("+JSON.stringify(key)+")");
 const actions = [["Proxy","Configure Proxy"],["Chain","Configure Proxy Hosts"],["Environment","Add Environment Variable"],["Theme","$Netcatty Dark"]];
 async function openChild(label) {
   await click(byText("button",label));
   await until("child replaces primary",()=>v("!"+p+" && !!"+handle));
   await delay(280);
   return await width();
 }
 async function back() {
   const backButton = parent+".querySelector('button')";
   await click(backButton);
   await until("parent restored",()=>v("!!"+p));
   await delay(280);
 }
 async function drag(delta, initial) {
   const r=await v("(()=>{const r="+handle+".getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()");
   const before = await stored();
   await v.send("Input.dispatchMouseEvent",{type:"mousePressed",...r,button:"left",buttons:1,clickCount:1});
   const end={x:r.x-delta,y:r.y};
   await v.send("Input.dispatchMouseEvent",{type:"mouseMoved",...end,buttons:1});
   await until("live width preview",async()=>Math.abs(await width()-initial-delta)<1);
   assert.equal(await stored(),before);
   await v.send("Input.dispatchMouseEvent",{type:"mouseReleased",...end,button:"left",buttons:0,clickCount:1});
   await until("committed width",async()=>Number(await stored())===initial+delta);
 }
 for (const expected of [380,440]) {
   for (const [name,label] of actions) {
     const result=await openChild(label);
     console.log(name,"child width",result,"stored",await stored());
     assert(Math.abs(result-expected)<1);
     if(expected===440 && name==="Theme") await drag(20,440);
     await back();
     const expectedParent=expected===380 ? 420 : name==="Theme" ? 460 : 440;
     console.log("Parent after returning from",name,await width());
     assert(Math.abs(await width()-expectedParent)<1);
   }
   if(expected===380)await drag(20,420);
 }
 for(const storedWidth of [null,440]){
   const values = [["netcatty_groups_v1",["Nested"]],["netcatty_group_configs_v1",[{path:"Nested",username:"fixture"}]],["netcatty_hosts_v1",[{...hosts[0],telnetEnabled:true,telnetPort:23}]]];
   for (const [key,value] of values) await v("localStorage.setItem("+JSON.stringify(key)+","+JSON.stringify(JSON.stringify(value))+");true");
   if(storedWidth===null)await v("localStorage.removeItem("+JSON.stringify(key)+")");else await v("localStorage.setItem("+JSON.stringify(key)+",'440')");
   await v("location.reload();true");
   p=q('[data-section="group-details-panel"]');
   await click(q('[data-group-path=Nested]'),"right");
   await click(byText('[role=menuitem]','Group Settings'));
   await until("Group settings",()=>v("!!"+p));
   const child = await openChild("Add Environment Variable");
   assert(Math.abs(child-(storedWidth||380))<1);await back();
   console.log("Group Env",child,"parent restored",await width(),"saved",await stored());
   p=q('[data-section="host-details-panel"]');
   await click(q('[data-host-id=ssh]'),"right");
   await click(byText('[role=menuitem]','Edit'));
   await until("SSH with companion",()=>v("!!"+p));
   await click(byText("button","Telnet"));
   const childTheme=await openChild("$Netcatty Dark");assert(Math.abs(childTheme-(storedWidth||380))<1);await back();
   console.log("Companion Telnet Theme",childTheme,"parent restored",await width(),"saved",await stored());
 }
 const groupInput = "[..."+p+".querySelectorAll('input')].find(e=>/group/i.test(e.placeholder))";
 await click(groupInput);
 await v.send("Input.insertText",{text:"NestedFixture"});
 const create = "[...document.querySelectorAll('[role=option]')].find(e=>e.textContent.includes('NestedFixture') && e.textContent.includes('Create Group'))";
 await click(create);
 await until("inline group creation persisted",()=>v("JSON.parse(localStorage.getItem('netcatty_groups_v1')||'[]').includes('NestedFixture')"));
 assert.equal(await v(groupInput+".value"),"NestedFixture");
 assert(Math.abs(await width()-440)<1);
 console.log("Inline Create Group kept the current 440px host form");
};
