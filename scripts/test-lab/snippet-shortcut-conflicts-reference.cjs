const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, attach, until, pid}) => {
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
  const windowId = name => xdo("search","--all","--onlyvisible","--pid",pid,"--name",name).split(/\s+/)[0];
  const first = await until("Vault window", () => windowId("Vault"));
  await main("window.netcatty.openSettingsWindow()");
  const settings = await attach("#/settings");
  const preferences = await until("Settings window", () => windowId("^netcatty Settings$"));
  const find = (text, selector="button") => `[...document.querySelectorAll(${JSON.stringify(selector)})].find(n=>
    (n.innerText.trim()===${JSON.stringify(text)} || n.ariaLabel===${JSON.stringify(text)}) && n.getBoundingClientRect().width)`;
  async function click(page, xid, selector, button=1) {
    await until("mounted "+selector, () => page(`!!(${selector})`));
    await page(`(${selector}).scrollIntoView({block:"center"})`);
    await delay(180);
    const point = await until("visible "+selector, () => page(`(() => {
      const node=${selector}; const rect=node?.getBoundingClientRect();
      return rect?.width && [Math.round(rect.x+rect.width/2), Math.round(rect.y+rect.height/2)];
    })()`));
    xdo("windowraise",xid,"windowfocus","--sync",xid);
    if (page === settings) {
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) {
        await page.send("Input.dispatchMouseEvent", {type,x:point[0],y:point[1],button:type==="mouseMoved"?"none":"left",clickCount:1});
      }
    } else {
      xdo("mousemove","--window",xid,...point,"click",button);
    }
    await delay(150);
  }
  const press = (query, button=1) => click(main, first, query, button);
  if (process.argv.includes("--historical-snippet-order")) {
    const original = {id:"recording-target", label:"A editing target", command:"pwd", shortkey:"Ctrl + Shift + F11", order:0};
    const owner = {id:"shortcut-owner", label:"Z imported shortcut", command:"pwd", shortkey:"Shift + Ctrl + F10", order:1};
    const imported = [original, owner];
    const store = "netcatty_snippets_v1";
    const stored = page => page(`JSON.parse(localStorage.getItem(${JSON.stringify(store)}))`);
    await main(`localStorage.setItem(${JSON.stringify(store)},${JSON.stringify(JSON.stringify(imported))});location.reload();true`);

    async function checkEditor(page, xid, surface) {
      const btn = label => click(page, xid, find(label));
      await btn(original.shortkey);
      xdo("key", "--clearmodifiers", "ctrl+shift+F10");
      const error = "This shortcut is already used by snippet: " + owner.label;
      await until(surface+" identifies the imported binding owner", () => page(`document.body.innerText.includes(${JSON.stringify(error)})`));
      const geometry = await page(`(() => {
        const recorder = [...document.querySelectorAll('button')].find(n => n.innerText.trim() === 'Press a key combination...');
        const warning = [...document.querySelectorAll('p')].find(n => n.innerText.trim() === ${JSON.stringify(error)});
        const button = recorder.getBoundingClientRect();
        const text = warning.getBoundingClientRect();
        return [button.height, text.height, text.top >= button.bottom];
      })()`);
      assert.equal(geometry[0], 40);
      assert(geometry[1] > 0 && geometry[2]);
      console.log(surface, "recorder and inline error heights", geometry.slice(0, 2).join(" "));
      xdo("key", "Escape");
      await until(surface+" preserved draft", () => page("!!("+find(original.shortkey)+")"));
      await btn("Save");
      const saved = await stored(page);
      assert.equal(saved.find(s=>s.id===owner.id).shortkey,owner.shortkey);
      assert.equal(saved.find(s=>s.id===original.id).shortkey,original.shortkey);
      console.log(surface,"rejects Ctrl + Shift + F10 owned by",owner.label,"with stored Shift + Ctrl + F10.");
    }

    await press(find("Scripts"));
    await press(find(original.label,"h4,span,div"),3);
    await press(find("Edit","[role=menuitem],button"));
    await checkEditor(main,first,"Vault Scripts");

    const title = "Script shortcut terminal";
    const sourceSession = {id:"snippet-key-terminal",protocol:"local",hostId:"key-local",hostLabel:title,hostname:"localhost",username:"",localShell:"/bin/bash",status:"connected"};
    const result = await main("window.netcatty.openSessionInNewWindow("+JSON.stringify({title,sourceSession,localShellType:"posix"})+")");
    assert.equal(result.success,true);
    const terminal = await attach("#/session-window");
    const second = await until("terminal window",()=>windowId(title));
    await until("live local terminal",()=>terminal("!!document.querySelector('.xterm-helper-textarea')"));
    await click(terminal,second,"document.querySelector('button[aria-label=Scripts] svg.lucide-zap')?.closest('button')");
    await click(terminal,second,find(original.label,"span,div"),3);
    await click(terminal,second,find("Edit","[role=menuitem],button"));
    await checkEditor(terminal,second,"Terminal script library");
    return;
  }
  await until("Shortcuts tab selected", async () => {
    if (await settings("("+find("Shortcuts","[role=tab]")+")?.ariaSelected==='true'")) return true;
    await click(settings,preferences,find("Shortcuts","[role=tab]"));
    return false;
  });
  async function editExisting() {
    await press(find("Scripts"));
    await press(find("Check Disk Space","h4,h3,span,div"),3);
    await press(find("Edit","[role=menuitem],button"));
  }
  async function rejected(input, chord, action) {
    await press(input);
    xdo("key","--clearmodifiers",chord);
    const error = await until("script rejects "+chord, () => main("document.body.innerText.split('\\n').find(s=>s.includes('This shortcut conflicts with'))"));
    assert(error.includes(action),error);
    console.log(chord,error);
    xdo("key","Escape");
    await delay(150);
  }
  const empty = find("Click to set shortcut");
  const captured = find("Ctrl + Shift + F9");
  const saved = "Object.keys(localStorage).filter(k=>k.includes('snippet')).some(k=>(localStorage.getItem(k)||'').includes('Ctrl + Shift + F9'))";
  await click(settings,preferences,"("+find("Rename File","span")+").parentElement.querySelector('[aria-label=\"Add shortcut\"]')");
  xdo("key","--clearmodifiers","ctrl+shift+F9");
  await until("saved SFTP extra",()=>main("JSON.parse(localStorage.getItem('netcatty_custom_key_bindings_v1')||'{}').bindings?.['sftp-rename']?.extra?.[0]?.pc==='Ctrl + Shift + F9'"));
  await editExisting();
  await press(empty);
  xdo("key","--clearmodifiers","ctrl+shift+F11");
  const unused = find("Ctrl + Shift + F11");
  await until("unused key accepted",()=>main("!!("+unused+")"));
  console.log("Active PC scheme accepts unassigned Ctrl + Shift + F11.");
  for (const [chord, name] of [["F2","Rename File"],["ctrl+4","Switch to Tab"],["ctrl+alt+Right","Move focus"]]) {
    await rejected(unused,chord,name);
  }
  await press(unused);
  xdo("key","--clearmodifiers","ctrl+shift+F9");
  await until("already mounted Vault accepted the changed chord",()=>main("!!("+captured+")"));
  await press(find("Save"));
  await until("script shortcut persisted",()=>main(saved));
  console.log("Already-mounted Vault accepted the new SFTP extra as a script shortcut.");
  await main("location.reload();true");
  await editExisting();
  await rejected(captured,"ctrl+shift+F9","Rename File");
  await press(find("Save"));
  assert.equal(await main(saved),true);
  console.log("After reload the SFTP extra blocks new recording; saving the existing script preserves the stored chord.");
  await main("window.netcatty.openSettingsWindow()");
  await until("Shortcuts tab selected", async () => {
    if (await settings("("+find("Shortcuts","[role=tab]")+")?.ariaSelected==='true'")) return true;
    await click(settings,preferences,find("Shortcuts","[role=tab]"));
    return false;
  });
  await click(settings,preferences,"document.querySelector('[data-state=active] [role=combobox]')");
  await click(settings,preferences,"[...document.querySelectorAll('[role=option]')].find(n=>n.innerText.includes('Disabled'))");
  await until("disabled scheme persisted",()=>main("localStorage.getItem('netcatty_hotkey_scheme_v1')==='disabled'"));
  await main("location.reload();true");
  await editExisting();
  let prior=captured;
  for(const [chord,label] of [["F2","F2"],["ctrl+4","Ctrl + 4"],["ctrl+alt+Right","Ctrl + Alt + →"]]){
    await press(prior);
    xdo("key","--clearmodifiers",chord);
    prior=find(label);
    await until("disabled scheme permits "+chord,()=>main("!!("+prior+")"));
  }
  await press(find("Save"));
  await until("disabled scheme shortcut persisted",()=>main("Object.keys(localStorage).filter(k=>k.includes('snippet')).some(k=>(localStorage.getItem(k)||'').includes('Ctrl + Alt + →'))"));
  console.log("Disabled scheme allowed SFTP, number range and arrow range chords; the edited script saved.");
};
