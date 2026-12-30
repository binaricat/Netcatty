const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function serialForm({mode, main, until, host, port, pid, wire, classFor, click, xdo, terminalTabs}) {
  assert(["edit", "modal"].includes(mode));
  const button = name => `[...document.querySelectorAll('button')].find(n=>n.offsetWidth && n.textContent.trim()===${JSON.stringify(name)})`;
  const field = id => classFor("#" + id);
  const inputs = ["serial-backspace", "byte-oriented-backspace", "local-echo", "line-mode", "serial-charset"];
  const state = () => main(`Object.fromEntries(${JSON.stringify(inputs)}.map(id=>{
    const n=document.getElementById(id); return [id,n.type==="checkbox"?n.checked:n.value||n.textContent.trim()];
  }))`);
  async function press(expr) {
    await until("scroll to " + expr, () => main(`(()=>{const n=${expr}; if(!n)return false; n.scrollIntoView({block:'center'}); return true})()`));
    await until("hit test " + expr, () => main(`(()=>{const n=${expr};const r=n.getBoundingClientRect();return n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))})()`));
    await click(main, expr);
  }
  async function geometry(entries) {
    const result = {};
    for (const [name, expr] of Object.entries(entries)) {
      result[name] = await main(`(()=>{const r=(${expr}).getBoundingClientRect();return [r.x,r.y,r.width,r.height]})()`);
    }
    console.log(mode, "controls [x,y,w,h]", JSON.stringify(result));
  }
  async function advanced() {
    await until("initially collapsed",()=>main(`(${button("Advanced")})?.getAttribute("aria-expanded")==="false"`));
    await press(button("Advanced"));
    await until("visible backspace control",()=>main("!!document.getElementById('serial-backspace')"));
    const geom = Object.fromEntries(inputs.map(id=>[id,field(id)]));
    await geometry({Advanced:button("Advanced"),...geom});
  }
  const card = classFor("[data-host-id=window-serial]");
  if (mode === "edit") {
    Object.assign(host, {hostname:port, backspaceBehavior:"ctrl-h"});
    host.serialConfig.backspaceBehavior = "default";
    await main(`localStorage.setItem("netcatty_hosts_v1",${JSON.stringify(JSON.stringify([host]))});location.reload();true`);
    await until("serial card",()=>main("!!"+card));
    const edit = async () => {
      await click(main, card, "right");
      await press("[...document.querySelectorAll('[role=menuitem]')].find(n=>n.textContent.trim()==='Edit')");
      await advanced();
    };
    await edit();
    assert.equal((await state())["serial-backspace"], "Default (DEL, 0x7F)");
    await press(field("serial-backspace"));
    await press("[...document.querySelectorAll('[role=option]')].find(n=>n.textContent.trim().startsWith('Ctrl+H'))");
    for (const id of ["byte-oriented-backspace", "local-echo", "line-mode"]) await press(field(id));
    await geometry({Cancel:button("Cancel"),Save:button("Save")});
    await press(button("Save"));
    const saved = await until("written override and cleared legacy field",async()=>{
      const h=await main("JSON.parse(localStorage.getItem('netcatty_hosts_v1'))[0]");
      const d=h.serialConfig;
      return d.backspaceBehavior==="ctrl-h" && d.lineMode && d.localEcho && d.byteOrientedBackspace && !("backspaceBehavior" in h) && h;
    });
    assert.equal(saved.charset,"UTF-8");
    console.log("persisted",saved.serialConfig);
    await edit();
    assert.deepEqual(await state(),{"serial-backspace":"Ctrl+H (BS, 0x08)","byte-oriented-backspace":true,"local-echo":true,"line-mode":true,"serial-charset":"UTF-8"});
    await press(button("Cancel"));
    await click(main,"[...document.querySelectorAll('[data-host-id=window-serial] span')].find(e=>e.textContent.trim()==='Serial ownership')");
    await until("startup reached PTY",()=>wire().includes(host.startupCommand));
  } else {
    const savedLabel = "Saved board";
    await press(button("Serial"));
    const portInput = classFor('input[placeholder="Select a port..."]');
    await press(portInput);
    await main.send("Input.insertText",{text:port});
    await press(`[...document.querySelectorAll('[role=option]')].find(n=>n.textContent.includes(${JSON.stringify(port)}))`);
    await advanced();
    assert.deepEqual(await state(),{"serial-backspace":"Default (DEL, 0x7F)","byte-oriented-backspace":false,"local-echo":false,"line-mode":false,"serial-charset":"UTF-8"});
    await press(field("line-mode"));
    await press(field("save-config"));
    await press(field("config-label"));
    const id=xdo("search","--onlyvisible","--pid",pid,"--name",".").split(/\s+/)[0];
    xdo("windowfocus","--sync",id,"key","--clearmodifiers","ctrl+a");
    await main.send("Input.insertText",{text:savedLabel});
    await geometry({SaveConfiguration:field("save-config"),Label:field("config-label"),Cancel:button("Cancel"),ConnectAndSave:button("Connect & Save")});
    await press(button("Connect & Save"));
    const saved = await until("independent saved board",async()=>(await main("JSON.parse(localStorage.getItem('netcatty_hosts_v1')||'[]')")).find(h=>h.label===savedLabel));
    assert.equal(saved.serialConfig.path,port);
    assert.equal(saved.serialConfig.lineMode,true);
    assert.equal(saved.charset,"UTF-8");
    assert.equal(Object.hasOwn(saved.serialConfig,"backspaceBehavior"),false);
    const sid=await until("independent live serial",async()=>(await terminalTabs(main))[0]);
    assert.notEqual(saved.id, "serial-"+sid);
    const title=await main(`document.querySelector('[data-tab-id="${sid}"]').textContent.trim()`);
    assert.equal(title, "Serial: "+port.split("/").at(-1));
    console.log("saved",saved.id,saved.label,saved.serialConfig,"launched","serial-"+sid,title);
  }
  await press(classFor(".xterm-screen"));
  const xwindow=xdo("search","--onlyvisible","--pid",pid,"--name",".").split(/\s+/)[0];
  xdo("windowraise",xwindow,"windowfocus","--sync",xwindow);
  await delay(200);
  const before=wire().length;
  xdo("type","--clearmodifiers","--delay","20","--","formtest");
  await delay(300);
  assert.equal(wire().slice(before),"");
  xdo("key","--clearmodifiers","BackSpace","Return");
  await until("line edit submitted to physical PTY",()=>wire().slice(before)==="formtes\r");
  console.log(mode,port,"PTY",Buffer.from(wire().slice(before)).toString("hex"));
};
