const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, attach, until, tmp, pid}) => {
  const script = path.join(tmp,"receiver.bash");
  fs.writeFileSync(script, [
    "stty raw -echo",
    'printf "%s %s\\n" "$$" "$(tty)" >> "$1/$2.boots"',
    'printf "ready %s\\r\\n" "$2"',
    'while IFS= read -r -N1 b; do printf "%s" "$b" >> "$1/$$.rx"; done',
  ].join("\n"));
  const ids = ["origin","orphan"];
  const sessions = ids.map(id => ({id, hostId:"host-"+id,hostLabel:id,hostname:"localhost",username:"",
    protocol:"local",localShell:"/bin/bash",localShellArgs:[script,tmp,id],status:"disconnected",restoreState:"restored-disconnected"}));
  const hosts = sessions.map(s=>({id:s.hostId,label:s.id,hostname:s.hostname,protocol:s.protocol,username:"",os:"linux",tags:[],localShell:s.localShell,localShellArgs:s.localShellArgs}));
  const prefs = {netcatty_hosts_v1:hosts,netcatty_restore_previous_session_v1:true,netcatty_terminal_compose_bar_open_v1:true,
    netcatty_session_restore_v1:{version:1,savedAt:Date.now(),activeTabId:"origin",tabOrder:["vault","origin","orphan","sftp"],sessions,workspaces:[]}};
  await until("main finished loading",()=>main('document.readyState==="complete" && !!document.querySelector("[data-tab-id=vault]")'));
  const appPages = async () => (await main.send("Target.getTargets")).targetInfos.filter(t => t.type==="page" && t.url.startsWith("app://netcatty/")).length;
  const initialPages = await appPages();
  for(const type of ["keyDown","keyUp"]) await main.send("Input.dispatchKeyEvent",{type,key:"n",code:"KeyN",windowsVirtualKeyCode:78,modifiers:2});
  await delay(240);
  assert.equal(await appPages(),initialPages,"ordinary Vault Ctrl+N window count");
  await main.send("Page.enable");
  await main.send("Page.addScriptToEvaluateOnNewDocument",{source:`for(const [k,v] of Object.entries(${JSON.stringify(prefs)}))localStorage.setItem(k,JSON.stringify(v))`});
  await main.send("Page.reload");
  const boots = id => {
    const file=path.join(tmp,id+".boots");
    return fs.existsSync(file) ? fs.readFileSync(file,"utf8").trim().split("\n").filter(Boolean) : [];
  };
  await until("two real Bash PTYs",()=>ids.every(id=>boots(id).length===1));
  const original=Object.fromEntries(ids.map(id=>[id,boots(id)[0]]));
  assert.notEqual(original.origin.split(" ")[1],original.orphan.split(" ")[1]);
  const tabs=page=>page("Array.from(document.querySelectorAll('[data-tab-id]'),e=>e.dataset.tabId)");
  const tab=id=>`document.querySelector('[data-tab-id="${id}"]')`;
  const within=(id,selector)=>`document.querySelector(${JSON.stringify((id?'[data-session-id="'+id+'"] ':'')+selector)})`;
  const item=label=>`Array.from(document.querySelectorAll('[role=menuitem]')).find(e=>e.innerText.trim().split("\\n")[0]===${JSON.stringify(label)})`;
  async function click(page,expr,button="left") {
    await page.send("Page.bringToFront");
    const point=await until("hittable "+expr,()=>page(`(()=>{const e=${expr};if(!e)return;const r=e.getBoundingClientRect();const x=r.x+(e.hasAttribute("data-tab-id")?Math.min(16,r.width/3):r.width/2),y=r.y+r.height/2;return r.width&&r.height&&e.contains(document.elementFromPoint(x,y))&&{x,y}})()`));
    for(const type of ["mousePressed","mouseReleased"]) await page.send("Input.dispatchMouseEvent",{type,button,clickCount:1,...point});
  }
  function read(boot) {
    const file=path.join(tmp,boot.split(" ")[0]+".rx");
    return fs.existsSync(file)?fs.readFileSync(file,"utf8"):"";
  }
  async function type(page,id,value,expected,compose=false) {
    const all=ids.flatMap(id=>boots(id));
    const before=all.map(boot=>read(boot).length);
    await click(page,within(id,compose?'textarea[placeholder]':'.xterm-screen'));
    await page.send("Input.insertText",{text:value});
    if(compose) for(const type of ["keyDown","keyUp"]) await page.send("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
    await until("expected PTYs receive "+value,()=>expected.every(boot=>read(boot).includes(value)));
    await delay(160);
    const chunks=all.map((boot,i)=>read(boot).slice(before[i]));
    for(let i=0;i<all.length;i++) assert.equal(chunks[i].split(value).length-1,expected.includes(all[i])?1:0,JSON.stringify({all,value,chunks}));
    console.log(value,JSON.stringify(chunks));
  }
  const broadcast=id=>within(id,'button[aria-label$=" Broadcast Mode"]');
  const compose=id=>within(id,"[data-compose-send-target]");
  function controls(id) {
    return main(`({toolbar:${broadcast(id)}?.getAttribute("aria-label")??null,compose:${compose(id)}?.dataset.composeSendTarget??null,editor:!!${within(id,"textarea[placeholder]")}})`);
  }
  async function state(id,toolbar,target) {
    await until("toolbar "+toolbar+" and compose "+target,async()=>{
      const s=await controls(id);return s.toolbar===toolbar&&s.compose===target&&s.editor;
    });
    console.log("main controls",id,await controls(id));
  }
  async function menu(id,label) {await click(main,tab(id),"right");await click(main,item(label));}
  async function move(preservesBroadcast=false) {
    await menu("orphan","Move Tab to New Window");
    const popup=await attach("#/terminal-popup");
    await until("source tab hidden and moved terminal rendered",async()=>!(await tabs(main)).includes("orphan")&&(await popup('!!document.querySelector(".xterm-screen")')));
    console.log("attached popup window dimensions", await popup("[window.outerWidth, window.outerHeight]"));
    assert.deepEqual(await tabs(popup),[]);
    assert.equal(boots("orphan")[0],original.orphan);
    await click(main,tab("origin"));
    await state("origin",preservesBroadcast?"Disable Broadcast Mode":null,preservesBroadcast?"all":null);
    return popup;
  }
  async function restored() {
    await until("exact original orphan tab returns",async()=>(await tabs(main)).includes("orphan"));
    await click(main,tab("origin"));
    await state("origin","Enable Broadcast Mode","active");
    assert.deepEqual(boots("orphan"),[original.orphan]);
  }
  await click(main,tab("origin"));
  await state("origin","Enable Broadcast Mode","active");
  await click(main,broadcast("origin"));
  await state("origin","Disable Broadcast Mode","all");
  await type(main,"origin","bothBeforeMove",Object.values(original));
  const popup=await move();
  await type(main,"origin","mainRegularAlone",[original.origin]);
  await type(main,"origin","mainComposeAlone",[original.origin],true);
  await type(popup,null,"samePtyInPopup",[original.orphan]);
  await click(popup,within(null,".xterm-screen"),"right");
  const popupMenu = await until("terminal menu in attached popup",()=>popup("Array.from(document.querySelectorAll('[role=menuitem]'),e=>e.innerText.split('\\n')[0]).filter(Boolean).join('|') || null"));
  console.log("attached window context menu",popupMenu);
  for (const type of ["keyDown","keyUp"]) await popup.send("Input.dispatchKeyEvent",{type,key:"Escape",code:"Escape",windowsVirtualKeyCode:27});
  await until("popup terminal context menu dismissed",()=>popup("!document.querySelector('[role=menu]')"));
  await click(popup,within(null,'button[aria-label="Close"]'));
  await restored();
  await click(main,tab("orphan"));
  await type(main,"orphan","samePtyReturned",[original.orphan]);

  await click(main,compose("orphan"));
  await state("orphan","Enable Broadcast Mode","all");
  await type(main,"orphan","composeIndependent",Object.values(original),true);
  const again=await move();
  await type(again,null,"samePtySecondMove",[original.orphan]);
  await again.send("Page.bringToFront");
  const xdo=(...args)=>execFileSync("xdotool",args.map(String),{encoding:"utf8"}).trim();
  const owned=xdo("search","--all","--onlyvisible","--pid",pid,"--name",".*").split(/\s+/);
  const focused=xdo("getwindowfocus");
  assert(owned.includes(focused),JSON.stringify({focused,owned}));
  assert.equal(xdo("getwindowname",focused),"orphan");
  const size=Object.fromEntries(xdo("getwindowgeometry","--shell",focused).split("\n").map(line=>line.split("=")));
  assert.deepEqual([Number(size.WIDTH),Number(size.HEIGHT)],await again("[outerWidth,outerHeight]"));
  execFileSync("/usr/bin/python3",["-c","import sys;sys.path.insert(0,sys.argv[1]);from native_x11 import X11Window;w=object.__new__(X11Window);w.window=sys.argv[2];w.request_close()",__dirname,focused]);
  await restored();
  await menu("orphan","Copy Tab to New Window");
  const peer=await attach("#/session-window");
  const independent=await until("full independent window with fresh Bash",async()=>{
    const t=await tabs(peer),other=t.find(x=>!["vault","sftp"].includes(x));
    return t.includes("vault")&&t.includes("sftp")&&other&&boots("orphan").length===2&&other;
  });
  assert.notEqual(independent,"orphan");
  const copy=boots("orphan")[1];
  assert.notEqual(copy.split(" ")[0],original.orphan.split(" ")[0]);
  assert.notEqual(copy.split(" ")[1],original.orphan.split(" ")[1]);
  assert((await tabs(main)).includes("orphan"));
  await type(peer,independent,"independentCopyOnly",[copy]);
  await click(main,tab("orphan"));
  await type(main,"orphan","independentOriginalOnly",[original.orphan]);
  console.log("Moved returns same PID/device",original.orphan,"copy new PID/device",copy,"copy session",independent);
  // Keep two ordinary recipients in the main window so exclusion cannot be
  // explained by the last-peer toggle automatically switching off.
  await click(main,tab("vault"));
  await click(main,`Array.from(document.querySelectorAll('[data-host-id="host-origin"] span')).find(e=>e.textContent.trim()==="origin")`);
  const extra = await until("additional ordinary Bash",()=>boots("origin")[1]);
  assert.notEqual(extra.split(" ")[1],original.origin.split(" ")[1]);
  await click(main,tab("origin"));
  await click(main,broadcast("origin"));
  await state("origin","Disable Broadcast Mode","all");
  const thirdPopup = await move(true);
  await type(main,"origin","remainingOrdinaryKeys",[original.origin,extra]);
  await type(main,"origin","remainingOrdinaryCompose",[original.origin,extra],true);
  await type(thirdPopup,null,"exclusiveThirdMove",[original.orphan]);
  await click(thirdPopup,within(null,'button[aria-label="Close"]'));
  await until("moved peer restored without restarting",async()=>(await tabs(main)).includes("orphan"));
  await click(main,tab("origin"));
  await state("origin","Disable Broadcast Mode","all");
  await type(main,"origin","allThreeAfterReturn",[original.origin,original.orphan,extra]);
  assert.deepEqual(boots("orphan"),[original.orphan,copy]);
};
