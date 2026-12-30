const assert = require("node:assert/strict");
const fs = require("node:fs");
const {execFileSync} = require("node:child_process");

module.exports = async ({ spec, main, until, pane, press, text, xdo, xid, server, card, delay }) => {
  const dialog = () => main("document.querySelector('[role=dialog]')?.innerText || ''");
  const hasPassphrase = () => main("!!document.querySelector('#passphrase-input')");
  async function measureDialog(expectedWidth) {
    const bounds = await until("credential dialog geometry after opening animation", () => main(`(() => {
      const dialog = document.querySelector('[role=dialog]');
      if (!dialog || dialog.getAnimations().some(a => a.playState === 'running')) return null;
      const r = dialog.getBoundingClientRect();
      const x = Math.round(r.right - 34), y = Math.round(r.top + 32);
      const closeControls = [...dialog.querySelectorAll('[data-dialog-close="true"]')]
        .filter(b => b.getAttribute('aria-hidden') !== 'true')
        .map(b => ({width:b.getBoundingClientRect().width, height:b.getBoundingClientRect().height}));
      return {width:r.width, viewport:innerWidth, x, y, closeControls, hitButton:!!document.elementFromPoint(x,y)?.closest('button')};
    })()`));
    assert.equal(bounds.width, expectedWidth, JSON.stringify(bounds));
    assert.deepEqual(bounds.closeControls, []);
    assert.equal(bounds.hitButton, false);
    xdo("mousemove", "--window", xid, String(bounds.x), String(bounds.y), "click", "1");
    await delay(300);
    assert(await dialog());
    console.log(`${spec.kind}: measured ${bounds.width}px in a ${bounds.viewport}px viewport; no visible header close button; top-right click kept dialog open.`);
  }
  const established = () => {
    const rows = execFileSync("docker", ["exec", spec.container, "sh", "-c", "cat /proc/net/tcp /proc/net/tcp6"], {encoding:"utf8"}).split("\n");
    return rows.map(line=>line.trim().split(/\s+/)).filter(w=>w[1]?.endsWith(":0016") && w[3]==="01").map(w=>[w[1],w[2]].join("/")).sort();
  };
  let before;
  async function localMarker(label) {
    const element = await until("visible terminal", () => main("(()=>{const e=[...document.querySelectorAll('.xterm')].find(n=>n.getBoundingClientRect().width);if(!e)return null;const b=e.getBoundingClientRect();return [Math.round(b.x+50),Math.round(b.y+80)]})()"));
    xdo("mousemove","--window",xid,...element,"click","1");
    await until("terminal input focused",()=>main("document.activeElement?.classList.contains('xterm-helper-textarea')"));
    xdo("type","--clearmodifiers","--delay","6","--",`echo ${label}-$$ >> '${spec.marker}'`);xdo("key","Return");
    await until(label+" entered the local PTY",()=>fs.existsSync(spec.marker)&&fs.readFileSync(spec.marker,"utf8").includes(label+"-"));
    return fs.readFileSync(spec.marker,"utf8").trim().split("\n").at(-1).split("-")[1];
  }
  if (spec.history) {
    const point = await main("(()=>{const b=document.querySelector('[data-host-id=local-proof]').getBoundingClientRect();return [Math.floor(b.x+b.width/2),Math.floor(b.y+b.height/2)]})()");
    xdo("mousemove","--window",xid,...point,"click","--repeat","2","--delay","65","1");
    await until("local terminal startup command finished",()=>fs.existsSync(require("node:path").join(require("node:path").dirname(spec.marker),"ready")));
    before = await localMarker("before");
    await press("document.querySelector('[aria-label=\"File Transfers\"]')");
    await press("[...document.querySelectorAll('[role=tab]')].find(n=>n.textContent.includes('Completed'))");
    await press("document.querySelector('[aria-label=\"Open target folder\"]')");
    await until("Open target folder mounted the previous local terminal's side panel", ()=>main("!!document.querySelector('[data-section=terminal-sftp-panel]')"));
    await until("side panel lists the local terminal's directory",()=>main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes(" + JSON.stringify(require("node:os").homedir()) + ")"));
    await press("document.querySelector('[aria-label=\"File Transfers\"]')");
    const prior = await localMarker("after");
    assert.equal(prior,before);
    assert.equal(await dialog(),"");
    const sshLog = spec.kind==="passphrase" ? "/tmp/remote-copy-sshd.log" : "/tmp/credential-sshd.log";
    const log = execFileSync("docker",["exec",spec.container,"cat",sshLog],{encoding:"utf8"});
    assert(!log.includes("Connection from "),log);
    assert.equal(server().length,0);
    console.log("Release transfer target on a local terminal showed its own local folder; no SSH dial for",spec.kind,"; same real local PTY",before);
    return;
  } else {
    await press(card, 3);
    await press(text("[role=menuitem]", "Open SFTP"));
  }
  if (spec.kind === "passphrase") {
    await until("original encrypted key passphrase", hasPassphrase);
    assert.equal(await main("document.activeElement?.id"), "passphrase-input");
    await measureDialog(500);
    xdo("key", "Escape");
    await until("Escape cancels passphrase", async () => !(await hasPassphrase()) && (await pane()).includes("Retry"));
    assert.equal(server().length, 0);
    console.log("Encrypted key passphrase: Escape cancelled; no file connection.");
    return;
  }
  await until("SSH trust or actual challenge", async () => /Add and continue|Keyboard.interactive|All configured authentication methods failed/i.test(await pane()));
  if ((await pane()).includes("Add and continue")) await press(text("button", "Add and continue"));
  if (spec.kind === "password") {
    await until("missing credentials error", async () => (await pane()).includes("All configured authentication methods failed"));
    assert.equal(await dialog(), "");
    assert((await pane()).includes("Retry"));
    assert.equal(server().length, 0);
    console.log("Password-only server: no saved password, no prompt, clear error and Retry.");
    return;
  }
  const challenge = async () => /Password|Interactive/i.test(await dialog()) && (await dialog()).includes("Cancel");
  await until("actual server's interactive challenge", challenge);
  assert.equal(await main("document.activeElement?.tagName"), "INPUT");
  const original = established();
  assert.equal(original.length, 1);
  await measureDialog(425);
  xdo("key", "Escape");
  await delay(400);
  assert(await challenge());
  assert.deepEqual(established(), original);
  xdo("mousemove", "--window", xid, "20", "230", "click", "1");
  await delay(400);
  assert(await challenge());
  assert.deepEqual(established(), original);
  await press(text("[role=dialog] button", "Cancel"));
  await until("explicit Cancel retired challenge", async () => !(await challenge()));
  await until("PAM closed TCP before the window is closed",()=>established().length === 0);
  assert.equal(server().length, 0);
  console.log("Interactive server challenge: Escape and backdrop preserved prompt; Cancel retired it.");
};
