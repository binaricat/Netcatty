const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {execFileSync} = require("node:child_process");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, attach, until, tmp, pid}) => {
  const login = process.argv.find(arg => /^--(telnet|serial)-login=/.test(arg));
  if (login) return require("./snippet-telnet-login-reference.cjs")({main, until, pid}, login.split("=")[1], login.startsWith("--serial-"));
  const scheme = process.argv.includes("--disabled") ? "disabled" : "pc";
  const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
  const quote = s => "'" + s.replaceAll("'", "'\\''") + "'";
  const file = path.join(tmp, "bash-shortcut-markers");
  const records = () => fs.existsSync(file) ? fs.readFileSync(file, "utf8").trim().split("\n") : [];
  const make = (id, label, shortkey, noAutoRun = false) => ({
    id, label, shortkey, noAutoRun,
    command: "printf '%s:%d\\n' "+quote(id)+' "$$" >> '+quote(file),
  });
  const snippets = [
    make("first","A duplicate first","Ctrl + Shift + F9"),
    make("duplicate","B duplicate second","Ctrl + Shift + F9"),
    make("draft","C no auto-run","Ctrl + Shift + F10",true),
    make("search","D conflicting terminal search","Ctrl + F"),
    make("quick","E conflicting app Quick Switch","Ctrl + J"),
    make("interrupt","F historical Ctrl+C","Ctrl + C"),
    {id:"parameters", label:"With variable", shortkey:"Ctrl + Shift + F11",
      command:`printf '%s:%d\\n' "{{word:default}}" "$$" >> ${quote(file)}`},
  ];
  const paced = process.env.NETCATTY_SNIPPET_PACED;
  if (paced) {
    const note = label => `printf '%s:%s\\n' ${label} "$$" >> ${quote(file)}`;
    const commands = [note("first")+"; sleep 5 && "+note("uninterrupted"), ...Array.from({length:6},(_,i)=>note("later-"+(i+1)))];
    snippets.splice(0,snippets.length,{id:"paced",label:"Paced Bash",shortkey:"Ctrl + Shift + F9",multiLineRunMode:"lineDelay",command:commands.join("\n")});
  }
  const rows = snippets.map((s,i)=>({...s,order:i}));
  await until("original Vault ready",()=>main("!!document.querySelector('[data-tab-id=vault]') && !!window.netcatty.openSessionInNewWindow"));
  await main(`localStorage.setItem("netcatty_snippets_v1",${JSON.stringify(JSON.stringify(rows))});localStorage.setItem("netcatty_hotkey_scheme_v1",${JSON.stringify(scheme)});location.reload();true`);
  await delay(400);
  await until("hydrated Vault",()=>main("!!document.querySelector('[data-tab-id=vault]')"));
  const title = "Saved snippet Bash " + scheme;
  const sourceSession = {id:"snippet-runtime-source",protocol:"local",hostId:"key-local",hostLabel:title,hostname:"localhost",username:"",localShell:"/bin/bash",status:"connected"};
  const result = await main("window.netcatty.openSessionInNewWindow("+JSON.stringify({title,sourceSession,localShellType:"posix"})+")");
  assert.equal(result.success,true);
  const term = await attach("#/session-window");
  const xid = await until("terminal X11 window",()=>xdo("search","--all","--onlyvisible","--pid",pid,"--name",title).split(/\s+/)[0]);
  const key = chord => xdo("windowraise",xid,"windowfocus","--sync",xid,"key","--clearmodifiers",chord);
  async function click(selector) {
    const pt = await until("visible "+selector,()=>term(`(()=>{const n=${selector};const r=n?.getBoundingClientRect();return r?.width&&[Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()`));
    xdo("windowraise",xid,"windowfocus","--sync",xid,"mousemove","--window",xid,...pt,"click",1);
  }
  const screen = "document.querySelector('.xterm-screen')";
  await click(screen);
  await until("focused xterm input",()=>term("document.activeElement.classList.contains('xterm-helper-textarea')"));
  const ready = path.join(tmp,"bash-ready");
  await until("Bash is connected and processes input",async()=>{
    if (fs.existsSync(ready)) return true;
    key("ctrl+u");
    xdo("type","--clearmodifiers","--delay","1",'test -n "$BASH_VERSION" && printf %d "$$" > '+quote(ready));
    key("Return");
    await delay(300);
    return fs.existsSync(ready);
  });
  if (paced) {
    const bashPid = fs.readFileSync(ready,"utf8");
    key("ctrl+shift+F9");
    await until("first paced line reached the original Bash",()=>records().includes("first:"+bashPid));
    const before = records();
    key("ctrl+c");
    await delay(2100);
    xdo("type","--delay","1","--", `printf '%s:%s\\n' manual "$$" >> ${quote(file)}`);
    key("Return");
    await until("same Bash remained usable after interruption",()=>records().includes("manual:"+bashPid));
    console.log("Bash",bashPid,"before interrupt",before,"after physical Ctrl+C",records());
    assert.deepEqual(records(),["first:"+bashPid,"manual:"+bashPid]);
    return;
  }
  key("ctrl+shift+F9");
  await until("first matching saved script ran",()=>records().length===1);
  const bashPid = Number(records()[0].split(":")[1]);
  assert(bashPid>1);
  assert.equal(fs.readFileSync(ready,"utf8"),String(bashPid));
  assert.deepEqual(records(),["first:"+bashPid]);
  key("ctrl+shift+F10");
  await delay(250);
  assert.deepEqual(records(),["first:"+bashPid]);
  key("Return");
  await until("pending snippet submitted by explicit Enter",()=>records().length===2);
  assert.equal(records()[1],"draft:"+bashPid);
  key("ctrl+f");
  await until("snippet beats terminal search",()=>records().length===3);
  assert.equal(records()[2],"search:"+bashPid);
  key("ctrl+j");
  await delay(650);
  const quickOpen = await term("!!document.querySelector('input[placeholder=\"Search hosts or tabs\"]')");
  console.log(scheme,"Ctrl+J",quickOpen?"opened Quick Switch":"kept terminal active",records());
  assert.equal(quickOpen,scheme==="pc");
  assert.equal(records().some(r=>r==="quick:"+bashPid),scheme==="disabled");
  if (quickOpen) key("Escape");
  await click(screen);
  key("ctrl+c");
  await delay(350);
  assert(!records().some(r=>r.startsWith("interrupt:")));
  const variable = "document.querySelector('#snippet-var-word')";
  const initialRecords = records();
  key("ctrl+shift+F11");
  await until("shortcut opens snippet variable input", () => term(`!!(${variable})`));
  const variableWidth = await term(`(${variable}).closest('[role=dialog]').getBoundingClientRect().width`);
  assert.equal(variableWidth, 520);
  console.log("Snippet variables dialog width", variableWidth);
  key("Escape");
  await until("cancelled variable form", () => term(`!(${variable})`));
  assert.deepEqual(records(), initialRecords);
  await delay(250);
  key("ctrl+shift+F9");
  await delay(400);
  assert.deepEqual(records(), initialRecords);
  await click(screen);
  key("ctrl+shift+F11");
  await until("shortcut reopens variable input", () => term(`!!(${variable})`));
  key("ctrl+a");
  xdo("type", "--clearmodifiers", "--delay", "1", "shortcut-value");
  key("Return");
  await until("resolved variable reached the same Bash", () => records().includes(`shortcut-value:${bashPid}`));
  const before = records();
  await click("document.querySelector('button[aria-label=\"Compose Bar\"]')");
  const compose = "[...document.querySelectorAll('textarea')].find(x=>x.getBoundingClientRect().width && !x.classList.contains('xterm-helper-textarea'))";
  await click(compose);
  await until("compose focused",()=>term("document.activeElement===("+compose+")"));
  key("ctrl+shift+F9");
  await delay(350);
  assert.deepEqual(records(),before);
  await click(screen);
  key("ctrl+shift+F9");
  await until("focus returned to the same real Bash",()=>records().length===before.length+1);
  assert.equal(records().at(-1),"first:"+bashPid);
  console.log(scheme, "Bash PID", bashPid, "first duplicate/explicit Enter/search precedence/Ctrl+C/Compose focus passed",records());
};
