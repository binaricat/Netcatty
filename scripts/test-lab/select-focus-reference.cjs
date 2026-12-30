const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function check(v, until) {
  const q = css => "document.querySelector(" + JSON.stringify(css) + ")";
  const byText = (selector, text) => "[...document.querySelectorAll(" + JSON.stringify(selector) +
    ")].find(e=>e.textContent.trim()===" + JSON.stringify(text) + ")";
  const group = q("[data-section=group-details-panel]");
  const host = q("[data-section=host-details-panel]");
  await until("main Vault", () => v("!!" + q("[data-tab-id=vault]")));
  const saved = {id:"ssh", label:"SSH fixture", hostname:"localhost", username:"fixture", os:"linux", tags:[], protocol:"ssh"};
  for (const [key,payload] of [["netcatty_hosts_v1",[saved]],["netcatty_groups_v1",["Nested"]],
    ["netcatty_group_configs_v1",[{path:"Nested",username:"fixture",backspaceBehavior:"ctrl-h"}]]]) {
    await v("localStorage.setItem("+JSON.stringify(key)+","+JSON.stringify(JSON.stringify(payload))+")");
  }
  await v("location.reload();true");
  async function click(expr, button="left") {
    await until("mounted "+expr,()=>v("!!("+expr+")"));
    await v("("+expr+").scrollIntoView({block:'center'});true");
    const point=await until("pointer hits "+expr,()=>v("(()=>{const e="+expr+";if(!e)return;const r=e.getBoundingClientRect();const x=r.x+r.width/2,y=r.y+r.height/2;return r.width&&r.height&&e.contains(document.elementFromPoint(x,y))&&{x,y}})()"));
    await v.send("Input.dispatchMouseEvent",{type:"mouseMoved",...point});
    await v.send("Input.dispatchMouseEvent",{type:"mousePressed",...point,button,buttons:button==="right"?2:1,clickCount:1});
    await v.send("Input.dispatchMouseEvent",{type:"mouseReleased",...point,button,buttons:0,clickCount:1});
    await delay(180);
  }
  const options = "[...document.querySelectorAll('[role=option]')].map(e=>e.textContent.trim())";
  const active = "document.activeElement?.closest('[role=option]')?.textContent.trim()";
  async function key(name, code, modifiers=0) {
    await v.send("Input.dispatchKeyEvent",{type:"rawKeyDown",key:name,code:name,windowsVirtualKeyCode:code,modifiers});
    await v.send("Input.dispatchKeyEvent",{type:"keyUp",key:name,code:name,windowsVirtualKeyCode:code,modifiers});
    await delay(120);
  }
  const backspaceTrigger = "([...document.querySelectorAll('[data-section=group-details-panel] [role=combobox]')].find(e=>e.closest('div.h-10.justify-between')?.textContent.includes('Backspace') || e.textContent.trim()==='^H (0x08)'))";
  for (const [before,after,arrow,code,value] of [["^H (0x08)","Default","ArrowUp",38,null],["Default","^H (0x08)","ArrowDown",40,"ctrl-h"]]) {
    await click(q("[data-group-path=Nested]"),"right");
    await click(byText("[role=menuitem]","Group Settings"));
    await until("group loaded",()=>v("!!"+group));
    await click(backspaceTrigger);
    await until("two Backspace options",async()=>JSON.stringify(await v(options))===JSON.stringify(["Default","^H (0x08)"]));
    assert.equal(await v(active),before);
    await key(arrow==="ArrowUp" ? "ArrowDown" : "ArrowUp", code===38 ? 40 : 38);
    assert.equal(await v(active),before);
    await key("Enter",13);
    await click(backspaceTrigger);
    assert.equal(await v(active),before);
    await key("Home",36);
    assert.equal(await v(active),"Default");
    await key("End",35);
    assert.equal(await v(active),"^H (0x08)");
    for (const modifiers of [0, 8]) {
      await key("Tab", 9, modifiers);
      assert.equal(await v(active), "^H (0x08)");
    }
    await key(before==="Default" ? "Home" : "End", before==="Default" ? 36 : 35);
    await key(arrow,code);
    await until("highlight moved to "+after,()=>v(active+"==="+JSON.stringify(after)));
    await key("Escape",27);
    assert.equal(await v(backspaceTrigger+".textContent.trim()"),before);
    await click(backspaceTrigger);
    assert.equal(await v(active),before);
    await key(arrow,code);
    await key("Enter",13);
    await until("choice rendered",()=>v(backspaceTrigger+".textContent.trim()==="+JSON.stringify(after)));
    await click(group+".querySelector('button[aria-label=Save]')");
    await until("group setting persisted",()=>v("((JSON.parse(localStorage.getItem('netcatty_group_configs_v1')).find(g=>g.path==='Nested').backspaceBehavior??null)==="+JSON.stringify(value)+")"));
    console.log("Group Backspace",before,"to",after,"saved",value);
  }
  await click(q("[data-host-id=ssh]"),"right");
  await click(byText("[role=menuitem]","Edit"));
  const login=host+".querySelector('[aria-label=\"Login method\"]')";
  await click(login);
  const labels = await v(options);
  assert.deepEqual(labels, ["Automatic","Password only","Key","Certificate"]);
  assert.equal(await v(active),"Automatic");
  await key("ArrowDown",40);
  assert.equal(await v(active),"Password only");
  await key("Enter",13);
  await until("password login chosen",()=>v(login+".textContent.trim()==='Password only'"));
  await click(byText("button","Configure Proxy"));
  const source = byText("[role=combobox]","Custom proxy");
  await click(source);
  assert.deepEqual(await v(options), ["Direct (no proxy)","Custom proxy"]);
  assert.equal(await v(active),"Custom proxy");
  await key("ArrowUp",38);
  assert.equal(await v(active),"Direct (no proxy)");
  await key("Enter",13);
  await until("direct proxy selected",()=>v("!!"+byText("[role=combobox]","Direct (no proxy)")));
  const proxy=q('[role=separator][aria-label="Resize panel width"]')+".parentElement";
  await click("[..."+proxy+".querySelectorAll('button')].find(e=>e.textContent.trim()==='Save')");
  await until("parent restored",()=>v("!!"+host));
  await click(host+".querySelector('button[aria-label=Save]')");
  const data="JSON.parse(localStorage.getItem('netcatty_hosts_v1')).find(h=>h.id==='ssh')";
  await until("login and direct proxy persisted",()=>v("(()=>{const h="+data+";return h.authMethod==='password' && h.directProxy===true})()"));
  console.log("SSH login Password only and proxy Direct persisted on host ssh");
};
