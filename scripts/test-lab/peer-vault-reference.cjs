const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");
const groups=["A-only","B-only","Folder A","Folder B"];
const source = {hostId:"unused",hostname:"localhost",username:"",tags:[],os:"linux",protocol:"local",localShell:"/bin/bash"};
exports.seed=async(main,until)=>{
  const hosts=[{...source,id:"alpha",label:"Alpha move"},{...source,id:"beta",label:"Beta move"},{...source,id:"kept",label:"Existing member",group:"B-only"}];
  for(const [key,obj] of [["netcatty_hosts_v1",hosts],["netcatty_groups_v1",groups]]){
    await main('localStorage.setItem('+JSON.stringify(key)+','+JSON.stringify(JSON.stringify(obj))+');true');
  }
  await main("location.reload();true");
  await until("seeded two hosts and group cards",()=>main('!!document.querySelector("[data-group-path]") && !!document.querySelector("[data-host-id=alpha]")'));
};
exports.run=async(main,peer,until,pid)=>{
  const xdo=(...args)=>execFileSync("xdotool",args.map(String),{encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
  const ids=()=>xdo("search","--all","--onlyvisible","--pid",pid,"--name",".*").split(/\s+/);
  const id=async title=>until("window "+title,()=>ids().find(i=>xdo("getwindowname",i)===title));
  const a=await id("Vaults"),b=await id("Route check");
  // Keep both content windows visible, so the panel opened in one cannot cover the pointer in the other.
  xdo("windowmove","--sync",a,"5","25");
  xdo("windowmove","--sync",b,"1450","25");
  async function click(view,xid,expr,button=1) {
    if (xdo("getwindowfocus") !== xid) {
      await view.send("Page.bringToFront",{});
    }
    xdo("windowraise",xid,"windowfocus","--sync",xid);
    const point=await until("click point "+expr,()=>view("(()=>{const e="+expr+";if(!e)return;e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();return r.width&&r.height&&[Math.floor(r.x+r.width/2),Math.floor(r.y+r.height/2)]})()"));
    const kind = button === 3 ? "right" : "left";
    const buttons = button === 3 ? 2 : 1;
    const pointer = {x:point[0], y:point[1]};
    await view.send("Input.dispatchMouseEvent", {type:"mouseMoved",...pointer});
    await view.send("Input.dispatchMouseEvent", {type:"mousePressed",...pointer,button:kind,buttons,clickCount:1});
    await view.send("Input.dispatchMouseEvent", {type:"mouseReleased",...pointer,button:kind,buttons:0,clickCount:1});
    await delay(160);
  }
  const group=g=>'document.querySelector('+JSON.stringify('[data-group-path="'+g+'"]')+')';
  const name=(root,selector,re)=>'[...'+root+'.querySelectorAll('+JSON.stringify(selector)+')].find(e=>'+re+'.test(e.textContent.trim()))';
  const dialog='document.querySelector("[role=dialog]")';
  const panel=(view)=>view('document.querySelector("[role=dialog] h2")?.textContent || ""');
  const sel=(view,xid,item)=>click(view,xid,name("document","[role=menuitem]",item));
  const btn=(view,xid,re)=>click(view,xid,name(dialog,"button",re));
  const stored=(view,key)=>view('JSON.parse(localStorage.getItem('+JSON.stringify(key)+'))');
  async function del(view,xid,g) {
    const deletion=name("document","[role=menuitem]","/^Delete(?: Group)?$/i");
    await until("group context menu for "+g,async()=>{
      if (await view("Boolean("+deletion+")")) return true;
      await click(view,xid,group(g),3);
      return view("Boolean("+deletion+")");
    });
    await sel(view,xid,"/^Delete(?: Group)?$/i");
    await until("group delete confirmation",async()=>/delete group/i.test(await panel(view)));
  }
  await click(peer,b,'document.querySelector("[data-tab-id=vault]")');
  await until("visible B-only in the independent Vault",()=>peer("(()=>{const e="+group("B-only")+";return e && e.getBoundingClientRect().height>0})()"));
  await del(main,a,"A-only");
  assert.equal(await panel(peer),"");
  await del(peer,b,"B-only");
  await btn(peer,b,"/^cancel$/i");
  assert.equal(await panel(peer),"");
  assert.match(await panel(main),/delete group/i);
  await btn(main,a,"/^delete(?: group)?$/i");
  await until("only A-only removed",async()=>JSON.stringify((await stored(main,"netcatty_groups_v1")).sort())===JSON.stringify(groups.slice(1).sort()));
  console.log("Electron B cancelled its own B-only confirmation while A retained its A-only dialog; A-only alone removed.");
  const move="/^Move to group \\(1\\)$/i";
  async function choose(view,xid,host,destination,start=true){
    if(start){
      await click(view,xid,'[...document.querySelectorAll("button")].find(b=>b.querySelector("svg[class*=square-check]"))');
      await click(view,xid,'document.querySelector("[data-host-id='+host+']")');
    }
    await click(view,xid,name("document","button",move));
    await until("move dialog",async()=>/move to group/i.test(await panel(view)));
    await click(view,xid,dialog+'.querySelector("[role=combobox]")');
    await click(view,xid,name("document",'[role=option]',new RegExp("^"+destination+"$").toString()));
  }
  await choose(main,a,"alpha","Folder A");
  assert.equal(await panel(peer),"");
  await choose(peer,b,"beta","Folder B");
  await btn(peer,b,"/^cancel$/i");
  assert.match(await panel(main),/move to group/i);
  await choose(peer,b,"beta","Folder B",false);
  await btn(peer,b,move);
  const location=async(view,h)=>(await stored(view,"netcatty_hosts_v1")).find(r=>r.id===h)?.group;
  await until("B moved only Beta",async()=>await location(peer,"beta")==="Folder B");
  assert.equal(await location(peer,"alpha"),undefined);
  await btn(main,a,move);
  await until("A moved only Alpha",async()=>await location(main,"alpha")==="Folder A");
  assert.equal(await location(main,"beta"),"Folder B");
  assert.equal(await location(main,"kept"),"B-only");
  console.log("Electron independent move targets and B-then-A persisted records verified.");

};
