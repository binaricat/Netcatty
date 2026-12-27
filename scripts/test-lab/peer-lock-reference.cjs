const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");

module.exports = async function verifyPeerLock({main, peer, attach, until, sourceSession, open, pid, debugPort}) {
  const password = "native test secret";
  const pages = [main,peer];

  const xdo = (...args) => execFileSync("xdotool",args.map(String),{encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
  const ids = () => xdo("search","--all","--onlyvisible","--pid",pid,"--name",".*").split(/\s+/);
  const xid = title => until("X11 window "+title,() => ids().find(id=>xdo("getwindowname",id)===title));
  const a = await xid("Vaults");
  const b = await xid("Route check");
  const next = {...sourceSession,id:"second-source", hostLabel:"Another session"};
  assert.equal((await open("openSessionInNewWindow",{title:"Another session",sourceSession:next,localShellType:"posix"})).success,true);
  const third = await attach("#/session-window");
  pages.push(third);
  const c = await xid("Another session");
  const gate = async (views, locked) => {
    for(const view of views) {
      await until("visible application gate "+locked, async()=> await view('Boolean(document.querySelector("[data-app-lock-overlay]"))')===locked);
      const state=await view("window.netcatty.getAppLockRuntimeState()");
      assert.equal(state.locked,locked);
    }
  };
  const unlock = async (page, id, candidate) => {
    await page.send("Page.bringToFront",{});
    const point = await page('(()=>{const r=document.querySelector("#app-lock-password").getBoundingClientRect();return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]})()');
    await until("password input has X11 and DOM focus",async()=>{
      xdo("windowraise",id,"windowfocus","--sync",id,"mousemove","--window",id,...point,"click","1");
      return xdo("getwindowfocus")===id && await page('document.activeElement?.id==="app-lock-password"');
    });
    xdo("key","--clearmodifiers","ctrl+a","BackSpace");
    await until("cleared password input",async()=>await page('document.querySelector("#app-lock-password").value')==="");
    xdo("type","--clearmodifiers","--delay","18","--",candidate);
    assert.equal(await page('document.querySelector("#app-lock-password").value'),candidate);
    xdo("key","--clearmodifiers","Return");
    if(candidate!==password) {
      await until("visible incorrect-password validation",async()=>await page('Boolean(document.querySelector("#app-lock-password[aria-invalid=true]:not(:disabled)"))'));
    }
  };
  if (process.env.NETCATTY_SNIPPET_LOCK_CASE === "vault") {
    return require("./snippet-lock-reference.cjs")({main, peer, until, xdo, a, b, pages, gate, password});
  }
  await open("requestAppLockPasswordChange",{nextPassword:password});
  await open("requestAppLockEnable");
  await open("setAppLockRuntimeLocked","manual"); await gate(pages,true);
  await unlock(third,c,"incorrect");
  await gate(pages,true);
  await unlock(third,c,password); await gate(pages,false);
  console.log("Full Electron three gated windows accepted password in the third. XIDs",a,b,c);

  await main("window.netcatty.setCloseToTray(false)");
  await main("window.netcatty.setAppLockTimeoutMinutes(0)");
  await main("void window.netcatty.windowClose()");
  await until("primary window removed",()=> !ids().includes(a));
  const remaining = (await (await fetch("http://127.0.0.1:"+debugPort+"/json/list")).json())
    .filter(p => p.type === "page").map(p => new URL(p.url).hash);
  assert.equal(remaining.filter(route => route === "#/session-window").length, 2);
  assert(!remaining.includes(""));
  await gate([peer,third],false);
  console.log("after primary close",ids(),await peer("document.title"),await third("document.title"));
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")'); await gate([peer,third],true);
  await unlock(third,c,password); await gate([peer,third],false);
  await third("void window.netcatty.windowClose()"); await until("third window removed",()=>!ids().includes(c));
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")'); await gate([peer],true);
  await unlock(peer,b,password); await gate([peer],false);
  console.log("Surviving Electron session window locked and unlocked after the primary and its sibling closed.");
};
