const assert = require("node:assert/strict");
const { setTimeout: delay } = require("node:timers/promises");

module.exports = async function ({main, peer, until, xdo, a, b, pages, gate, password}) {
  const row = {id:"recorded-draft", label:"A lock draft", command:"pwd", shortkey:"Ctrl + Shift + F9",order:0};
  const saved = () => main("JSON.parse(localStorage.getItem('netcatty_snippets_v1'))");
  const firstOrigin = await main("performance.timeOrigin");
  await main("localStorage.setItem('netcatty_snippets_v1'," + JSON.stringify(JSON.stringify([row])) + ");location.reload();true");
  await until("Vault reload complete",async()=> await main("performance.timeOrigin") !== firstOrigin &&
    await main("Boolean(document.querySelector('[data-tab-id=vault]'))"));
  const byText = (selector, text) => `[...document.querySelectorAll(${JSON.stringify(selector)})].find(n=>
    (n.innerText.trim()===${JSON.stringify(text)} || n.ariaLabel===${JSON.stringify(text)}) && n.getBoundingClientRect().width)`;
  async function click(selector, text, button=1) {
    const target=byText(selector,text);
    await until("mounted " + text, () => main("Boolean("+target+")"));
    await main("("+target+").scrollIntoView({block:'center'})");
    await delay(180);
    const point=await main("(()=>{const r=("+target+").getBoundingClientRect();return [Math.round(r.x+r.width/2), Math.round(r.y+r.height/2)]})()");
    await main.send("Page.bringToFront",{});
    xdo("windowraise",a,"windowfocus","--sync",a);
    for (const type of ["mouseMoved","mousePressed","mouseReleased"]) {
      await main.send("Input.dispatchMouseEvent", {type,x:point[0],y:point[1],
        button:type==="mouseMoved" ? "none" : button===3 ? "right" : "left",clickCount:1});
    }
    await delay(160);
  }
  await peer("window.netcatty.requestAppLockPasswordChange({nextPassword:" + JSON.stringify(password) + "})");
  await peer("window.netcatty.requestAppLockEnable()");
  await gate(pages,false);
  await click("button", "Scripts");

  await click("h4,span,div", row.label, 3);
  await click("[role=menuitem],button", "Edit");
  await click("button", row.shortkey);
  const listening=byText("button","Press a key combination...");
  await until("Vault recorder is waiting",()=>main("Boolean("+listening+")"));
  xdo("windowraise",b,"windowfocus","--sync",b);
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")');
  const isListening=()=>main("[...document.querySelectorAll('button')].some(b=>b.textContent.includes('Press a key combination'))");
  await gate(pages,true);
  await main("window.snippetLockSubmitClicks=[]; window.addEventListener('click',event=>{const button=event.target.closest('button');if(button?.type==='submit'&&button.closest('[data-app-lock-overlay]'))window.snippetLockSubmitClicks.push({trusted:event.isTrusted,detail:event.detail});},true);");
  assert.equal(await isListening(),true);
  await main.send("Page.bringToFront",{});
  xdo("windowraise",a,"windowfocus","--sync",a);
  await until("lock input got X11 and DOM focus",async()=>xdo("getwindowfocus")===a &&
    await main('document.activeElement?.id==="app-lock-password"'));
  xdo("type","--clearmodifiers","--delay","10","--",password);
  assert.equal(await main('document.querySelector("#app-lock-password").value'),password);
  assert.equal(await isListening(),true);
  xdo("key","--clearmodifiers","Return");
  await gate(pages,false);
  await until("same-window recorder left listening after the default submit",()=>main("Boolean("+byText("button",row.shortkey)+")"));
  assert(!await isListening());
  const submits=await main("window.snippetLockSubmitClicks");
  assert.deepEqual(submits,[{trusted:true,detail:0}]);
  assert.deepEqual(await saved(),[row]);
  console.log("Vault kept listening throughout keyboard password entry. Enter activated one trusted default-submit click (detail 0), restored the old label, and left persisted data unchanged.");
  await click("button",row.shortkey);
  await until("same Vault recorder rearmed",()=>main("Boolean("+listening+")"));
  xdo("windowraise",b,"windowfocus","--sync",b);
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")');
  await gate(pages,true);
  await peer.send("Page.bringToFront",{});
  xdo("windowraise",b,"windowfocus","--sync",b);
  await until("peer password has actual X11 and DOM focus",async()=>xdo("getwindowfocus")===b &&
    await peer('document.activeElement?.id==="app-lock-password"'));
  xdo("type","--clearmodifiers","--delay","10","--",password);
  xdo("key","Return");
  await gate(pages,false);
  await until("peer submit preserved original Vault listening",()=>main("Boolean("+listening+")"));
  assert.deepEqual(await saved(),[row]);
  console.log("Authorized Enter in a different window retained the original Vault listening state and saved binding.");
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")');
  await gate(pages,true);
  await main.send("Page.bringToFront",{});
  xdo("windowraise",a,"windowfocus","--sync",a);
  await until("main password focused again",()=>main('document.activeElement?.id==="app-lock-password"'));
  xdo("type","--clearmodifiers","--delay","10","--","incorrect-test-password");
  assert(await isListening());
  xdo("key","Return");
  await until("incorrect password shows validation",()=>main('!!document.querySelector("#app-lock-password[aria-invalid=true]")'));
  await gate(pages,true);
  assert.equal(await isListening(),false);
  assert.deepEqual(await saved(),[row]);
  await peer.send("Page.bringToFront",{});
  xdo("windowraise",b,"windowfocus","--sync",b);
  await until("peer password focused again",()=>peer('document.activeElement?.id==="app-lock-password"'));
  xdo("type","--clearmodifiers","--delay","10","--",password);
  xdo("key","Return");
  await gate(pages,false);
  await until("old binding after rejected submit",()=>main("Boolean("+byText("button",row.shortkey)+")"));
  assert.deepEqual(await saved(),[row]);
  console.log("A rejected Enter ended listening only in the submitting window. All gates stayed locked until the peer supplied the correct password.");

  await click("button",row.shortkey);
  await until("recorder rearmed before testing the pointer",()=>main("Boolean("+listening+")"));
  await peer('window.netcatty.setAppLockRuntimeLocked("manual")');
  await gate(pages,true);
  await main.send("Page.bringToFront",{});
  xdo("windowraise",a,"windowfocus","--sync",a);
  const field = await main(`(() => {
    const box = document.querySelector('#app-lock-password').getBoundingClientRect();
    return [Math.round(box.x + box.width / 2), Math.round(box.y + box.height / 2)];
  })()`);
  xdo("mousemove","--window",a,...field,"click",1);
  await until("password field click ended the recorder",async()=>!await isListening());
  await gate(pages,true);
  await peer.send("Page.bringToFront",{});
  xdo("windowraise",b,"windowfocus","--sync",b);
  await until("peer password owns focus after pointer dismissal",()=>peer('document.activeElement?.id==="app-lock-password"'));
  xdo("type","--clearmodifiers","--delay","10","--",password);
  xdo("key","Return");
  await gate(pages,false);
  assert.deepEqual(await saved(),[row]);
  console.log("A physical click on the locked recorder window ended capture before the peer unlocked it.");
};
