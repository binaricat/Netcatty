const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");

module.exports = async ({ child, main, until, launch, attach, mode }) => {
  const xdo=(...args)=>execFileSync("xdotool",args.map(String),{encoding:"utf8"}).trim();
  const store = "netcatty_identities_v1";
  const get=()=>main("JSON.parse(localStorage.getItem("+JSON.stringify(store)+"))");
  const query=s=>"document.querySelector("+JSON.stringify(s)+")";
  function byText(tag,label) {
    return "[...document.querySelectorAll("+JSON.stringify(tag)+")].find(n=>n.innerText.trim()==="+JSON.stringify(label)+" && n.getBoundingClientRect().width)";
  }
  async function measure(node, label) {
    const dimensions = await until("layout for " + label, () => main(`(async () => {
      const control = ${node};
      if (!control) return null;
      const overlay = control.closest('[role=dialog]') || control;
      await Promise.all(overlay.getAnimations().map(animation => animation.finished.catch(() => {})));
      const rect = control.getBoundingClientRect();
      return rect.width && rect.height && [rect.width, rect.height];
    })()`));
    console.log(mode, label, dimensions);
  }
  let rootId;
  async function click(node,button=1) {
    const [x,y]=await until("visible "+node,()=>main("(()=>{const n="+node+";if(!n)return;const r=n.getBoundingClientRect();const x=Math.round(r.x+r.width/2),y=Math.round(r.y+r.height/2);return r.width && n.contains(document.elementFromPoint(x,y)) && [x,y]})()"));
    const xid=rootId ||= xdo("search","--all","--onlyvisible","--pid",child.pid,"--name",".+").split(/\s+/)[0];
    xdo("windowraise",xid,"windowfocus","--sync",xid,"mousemove","--window",xid,x,y,"click",button);
  }
  async function restart() {
    rootId=undefined;
    const old = child.pid; await main("window.netcatty.quitApp();true").catch(()=>{});
    await until("old process exited",()=>child.exitCode!==null||child.signalCode!==null);
    ({ child, main }=await launch());assert.notEqual(child.pid,old);
    await until("new Vault mounted",()=>main("!!"+query("[data-vault-nav-item=keys]")));
  }
  await until("initial Vault",()=>main("!!"+query("[data-vault-nav-item=keys]")));
  await main("localStorage.setItem('netcatty_locale_v1','en'); localStorage.setItem('netcatty_notes_v1','[]'); localStorage.removeItem("+JSON.stringify(store)+");true");
  if (mode === "group") {
    const caseGroup = {path:"Profile", vncConfig:{enabled:true, useHostCredentials:false}};
    const host = {id:"member", label:"Profile member", hostname:"localhost", username:"", tags:[], os:"linux", protocol:"local", group:"Profile"};
    for (const [key,data] of [["netcatty_hosts_v1",[host]],["netcatty_groups_v1",["Profile"]],["netcatty_group_configs_v1",[caseGroup]]]) {
      await main("localStorage.setItem("+JSON.stringify(key)+","+JSON.stringify(JSON.stringify(data))+")");
    }
  }
  await restart(); assert.equal(await get(),null);
  let first;
  if (mode === "group") {
    await click(query("[data-group-path=Profile]"),3);
    await click(byText("[role=menuitem]","Group Settings"));
    await click(query("[data-group-protocol=vnc]"));
    for (const [selector,value] of [["input[placeholder*=username i]","identity-test-user"],["input[type=password]","loopback-test-only"]]) {
      const expr=query("[data-section=group-details-panel] "+selector);
      await main(`(${expr})?.scrollIntoView({block:"center"});true`);
      await click(expr);xdo("type","--clearmodifiers","--",value);
    }
    const saveGroup = byText('[data-section="group-details-panel"] button', 'Save');
    await measure(saveGroup, 'Group Save');
    await click(saveGroup);
    first = await until("group login created",async()=> (await get())?.[0]);
    assert.equal(first.label,"Profile VNC"); assert.equal(first.username,"identity-test-user");
    assert.equal(await main("JSON.parse(localStorage.getItem('netcatty_group_configs_v1'))[0].vncConfig.identityId"),first.id);
    await click(query("[data-vault-nav-item=keys]"));
  } else {
    assert(["peer","keychain","failure"].includes(mode));
    await click(query("[data-vault-nav-item=keys]"));
    const newIdentity = byText("button", "New Identity");
    await measure(newIdentity, 'New Identity');
    await click(newIdentity);
    await until('empty identity form Save is disabled', () => main('(' + byText('button', 'Save') + ')?.disabled'));
    for (const [placeholder,value] of [["Label","Identity storage proof"],["Username","ident-test-user"],["Enter password","loopback-test-only"]]){
      await click(query('input[placeholder="'+placeholder+'"]'));xdo("type","--clearmodifiers","--",value);
    }
    if (mode === "peer") {
      const sourceSession={id:"identity-source",protocol:"local",hostId:"local",hostLabel:"Identity peer",hostname:"localhost",username:"",localShell:"/bin/sh",status:"connected"};
      assert((await main("window.netcatty.openSessionInNewWindow("+JSON.stringify({title:"Identity peer",sourceSession,localShellType:"posix"})+")")).success);
      const peer=await attach("#/session-window");
      const xid=await until("second process window",()=>xdo("search","--all","--onlyvisible","--pid",child.pid,"--name","^Identity peer$").split(/\s+/)[0]);
      await until("secondary terminal running",()=>peer("!!document.querySelector('.xterm-screen')?.getBoundingClientRect().height"));
      async function clickPeer(expr) {
        const [x,y] = await until("peer "+expr,()=>peer("(()=>{const n="+expr+";if(!n)return;const r=n.getBoundingClientRect();const x=Math.round(r.x+r.width/2),y=Math.round(r.y+r.height/2);return r.width&&r.height&&n.contains(document.elementFromPoint(x,y))&&[x,y]})()"));
        await peer.send("Page.bringToFront",{});
        xdo("windowraise",xid,"windowfocus","--sync",xid,"mousemove","--window",xid,x,y,"click",1);
      }
      await clickPeer(query("[data-tab-id=vault]"));
      await clickPeer(query("[data-vault-nav-item=notes]"));
      await clickPeer("("+byText("button","New Note")+' || document.querySelector("aside button:has(>svg.lucide-file-text)"))');
      await until("peer note stored",()=>peer("JSON.parse(localStorage.getItem('netcatty_notes_v1'))?.length===1"));
      assert.equal(await get(),null);
      await main.send("Page.bringToFront",{});
    }
    const saveIdentity = byText("button", "Save");
    await measure(saveIdentity, 'Save Identity');
    if (mode === "failure") {
      const filler = 'first-identity-disposable-quota-fixture';
      const used = await main(`(() => {
        const key = ${JSON.stringify(filler)};
        const warn = console.warn.bind(console);
        window.identityStorageWarnings = [];
        console.warn = (...args) => {
          const message = String(args[0]);
          if (message.includes('QuotaExceededError writing key')) window.identityStorageWarnings.push(message);
          warn(...args);
        };
        const byteChunk = window.crypto.getRandomValues(new Uint8Array(48*1024));
        const chunk = btoa(String.fromCharCode(...byteChunk));
        let chars = 0, failed = false;
        for (let n = 0; n < 1024; n++) {
          try { localStorage.setItem(key + n,chunk); chars += chunk.length; }
          catch (e) {if(e.name !== 'QuotaExceededError') throw e; failed = true; break;}
        }
        if (failed) for (let step=chunk.length; step>=1; step/=2) {
          try { localStorage.setItem(key+':'+step,chunk.slice(0,step));chars+=step; }
          catch(e){if(e.name!=='QuotaExceededError')throw e;}
        }
        return chars;
      })()`);
      assert(used > 0 && used < 64 * 1024 * 1024, "Filler should reach Chromium's quota within its test budget");
      const probe = await main(`(() => {
        try { localStorage.setItem('fixture.probe','x'.repeat(256)); localStorage.removeItem('fixture.probe'); return null; }
        catch (error) { return error.name; }
      })()`);
      assert.equal(probe, "QuotaExceededError");
      await click(saveIdentity);
      const warning = await until("the real adapter reported the identity write quota failure", () =>
        main('window.identityStorageWarnings.find(message => message.includes(' + JSON.stringify(store) + '))'));
      console.log("Filled temporary localStorage", used, "chars.", warning);
      const open=await main("!!document.querySelector('input[placeholder=Username]')");
      const card=await main("!!("+byText("div.truncate","Identity storage proof")+")");
      assert.equal(await get(),null);
      assert.equal(open,false); assert.equal(card,true);
      console.log("Electron refused identity write, editor open:",open,"in-memory card:",card,"disk still empty");
      await main("Object.keys(localStorage).filter(k=>k.startsWith("+JSON.stringify(filler)+")).forEach(k=>localStorage.removeItem(k));true");
      await restart();await click(query("[data-vault-nav-item=keys]"));
      assert.equal(await main("!!("+byText("div.truncate","Identity storage proof")+")"),false);
      assert.equal((await get())?.length || 0,0);
      console.log("Cold restart after failed write: no matching identity in the window or in storage.");
      return;
    }
    await click(saveIdentity);
    first = await until("first saved identity",async()=> (await get())?.[0]);
    assert.equal(first.label,"Identity storage proof");assert.equal(first.username,"ident-test-user");assert(first.password);
  }
  await click(byText("div.truncate",first.label));
  const updatedLabel = 'Edited first login';
  for (const [selector, value] of [['input[placeholder="Label"]', updatedLabel], ['input[placeholder="CORP or AD domain"]', 'CORP']]) {
    await click(query(selector));
    xdo('key', 'ctrl+a');
    xdo('type', '--clearmodifiers', '--', value);
  }
  await click(byText('button', 'Update'));
  await until('updated label and domain on the same stored identity', async () => {
    const updated = (await get())?.[0];
    return updated?.id === first.id && updated.label === updatedLabel && updated.domain === 'CORP';
  });
  await restart();
  assert.equal((await get())?.[0]?.domain, 'CORP');
  await click(query('[data-vault-nav-item=keys]'));
  await click(byText("div.truncate",updatedLabel),3);
  await click(byText('[role="menuitem"]',"Delete"));
  await measure(query('[role="dialog"]'), 'Delete Identity');
  await click(byText('[role="dialog"] button',"Delete"));
  await until("last identity removed from storage",async()=>Array.isArray(await get()) && (await get()).length===0);
  await restart();assert.deepEqual(await get(),[]);
  if (mode === "peer")
    assert.equal(await main("JSON.parse(localStorage.getItem('netcatty_notes_v1')).length"),1);
  console.log("Release Keychain first password identity, confirmed deletion and cold restart",mode,first.id);
};
