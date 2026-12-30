const assert = require("node:assert/strict"),
  {
    execFileSync
  } = require("node:child_process");
module.exports = async ({
  spec,
  main,
  until,
  press,
  text,
  xdo,
  xid,
  delay,
  attach
}) => {
  const exec = (...args) => execFileSync("docker", ["exec", spec.container, ...args], {
    encoding: "utf8"
  }).trim();
  const sessions = () => exec("cat", "/tmp/remote-copy-sshd.log"),
    count = needle => sessions().split(needle).length - 1;
  const tabs = target => target("[...document.querySelectorAll('[data-tab-id]')].map(n=>n.dataset.tabId)");
  const xkeys = (...a) => execFileSync("xdotool", a.map(String), {
    encoding: "utf8"
  }).trim();
  const q = s => "document.querySelector(" + JSON.stringify(s) + ")";
  const canvas = "[...document.querySelectorAll('.xterm-screen')].find(n=>n.offsetWidth&&n.getBoundingClientRect().x>=0&&n.getBoundingClientRect().x<innerWidth)";
  const item = name => text('[role=menuitem]', name);
  const panel = target => target("({sftp:document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes('only-on-remote')??null,browser:document.querySelector('[data-section=host-browser-panel]')?.dataset.browserHostId??null})");
  async function mouse(target, selector, button = "left", offset = false) {
    const coords = await until("element " + selector, () => target("(()=>{const n=(" + selector + ");if(!n)return;const r=n.getBoundingClientRect();const x=r.x+" + (offset ? "50" : "r.width/2") + ",y=r.y+" + (offset ? "50" : "r.height/2") + ";return r.width&&r.height&&{x,y}})()"));
    for (const type of ["mousePressed", "mouseReleased"]) await target.send("Input.dispatchMouseEvent", {
      type,
      button,
      clickCount: 1,
      ...coords
    });
  }
  async function menu(target, selector, action, c = false) {
    await mouse(target, selector, "right", c);
    await mouse(target, item(action));
  }
  let card = q("[data-host-id=tools-ssh]");
  const point = await main("(()=>{const r=(" + card + ").getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2].map(Math.floor)})()");
  xdo("mousemove", "--window", xid, ...point, "click", "--repeat", "2", "--delay", "65", "1");
  if ((await until("SSH trust or shell", async () => sessions().includes("Starting session: shell") ? "ready" : (await main("document.body.innerText.includes('Add and continue')")) ? "verify" : null)) === "verify") await press("[...document.querySelectorAll('button')].find(n=>n.innerText==='Add and continue')");
  await until("server accepted shell", () => count("Starting session: shell") > 0);
  const id = await until("source tab", async () => (await tabs(main)).find(n => !["sftp", "vault", "logs"].includes(n))),
    tab = q('[data-tab-id="' + id + '"]');
  async function prove(target, name, win, probe = false) {
    xkeys("windowraise", win, "windowfocus", "--sync", win);
    await mouse(target, canvas, "left", true);
    xkeys("type", "--clearmodifiers", "--delay", "4", "--", "printf '%s' '" + name + "' > /tmp/probe-" + name);
    xkeys("key", "Return");
    const read = () => exec("sh", "-c", "cat /tmp/probe-" + name + " 2>/dev/null || true") === name;
    if (probe) {
      await delay(450);
      assert(read(), "reference main window can also write to moved SSH");
      console.log("main after forwarded Browser can send bytes to moved SSH", read());
    } else await until("SSH accepted " + name, read);
  }
  for (const mode of ["Copy", "Move"]) {
    const route = mode === "Copy" ? "#/session-window" : "#/terminal-popup";
    await menu(main, tab, mode + " Tab to New Window");
    const peer = await attach(route);
    await until(mode + " terminal", () => peer("!!(" + canvas + ")"));
    if (mode === "Move") await until("moved source hidden", async () => !(await tabs(main)).includes(id));
    const pid = xkeys("getwindowpid", xid);
    const win = await until("peer X11 window", () => xkeys("search", "--all", "--onlyvisible", "--pid", pid, "--name", ".+").split(/\s+/).find(w => w !== xid));
    await delay(700);
    console.log(mode, "peer contents", await peer("document.body.innerText.slice(-620)"), "authenticated shells", count("Starting session: shell"));
    const pw = await peer("!!document.querySelector('input[type=password]')");
    if (pw) {
      await mouse(peer, q('input[type=password]'));
      xkeys("type", "--clearmodifiers", "--", spec.hosts[0].password);
      xkeys("key", "Return");
    }
    await until("copied SSH ready", () => count("Starting session: shell") >= 2);
    await prove(peer, "before" + mode, win);
    const before = count("subsystem 'sftp'");
    await menu(peer, canvas, "Open SFTP", true);
    if (mode === "Copy") await until("copied window owns remote listing", async () => (await panel(peer)).sftp);else await delay(600);
    assert.equal((await panel(main)).sftp, null);
    assert.equal((await panel(peer)).sftp, mode === "Copy" ? true : null);
    assert.equal(count("subsystem 'sftp'") - before, mode === "Copy" ? 1 : 0);
    console.log(mode, "SFTP main + peer", await panel(main), await panel(peer), "real SFTP subsystem", before, count("subsystem 'sftp'"));
    await menu(peer, canvas, "Open Browser", true);
    await until(mode + " Browser belongs to the expected window", async () => (await panel(mode === "Copy" ? peer : main)).browser === "tools-ssh");
    assert.equal((await panel(mode === "Copy" ? main : peer)).browser, null);
    console.log(mode, "Browser main + peer", await panel(main), await panel(peer), "main tabs", await tabs(main));
    if (mode === "Move") console.log("main after forwarded browser", await main("({visibleTerminals:[...document.querySelectorAll('.xterm-screen')].filter(n=>{const r=n.getBoundingClientRect();return r.width&&r.x>=0&&r.x<innerWidth}).length,visibleAreas:[...document.querySelectorAll('[data-section]')].filter(n=>n.offsetWidth).map(n=>n.dataset.section).filter(n=>/pane|layer|terminal/.test(n)).slice(-22),texts:document.body.innerText.slice(-310)})"), "main focused", xkeys("getwindowfocus") === xid, "shell count", count("Starting session: shell"));
    if (mode === "Move") await prove(main, "mainWithMovedBrowser", xid, true);
    if (mode === "Move") {
      const remotePath = "/home/nctclone/forwarded-browser-files";
      exec("sh", "-ec", "mkdir -p " + remotePath + " && printf forwarded > " + remotePath + "/forwarded-files-proof");
      const tool = kind => q('[data-section="terminal-side-panel-tabs"] [data-tab-id="' + kind + '"]');
      await mouse(main, tool("notes"));
      await until("Notes belongs to moved-session pane", () => main("!!document.querySelector('[data-section=terminal-side-panel-pane][data-pane-tool=notes]')"));
      const beforeFiles = count("subsystem 'sftp'");
      await mouse(main, tool("sftp"));
      await until("moved SSH remote home listing", async () => (await panel(main)).sftp);
      assert.equal(count("subsystem 'sftp'"), beforeFiles + 1);
      const pathSelector = '[data-section="terminal-sftp-panel"] [data-section="terminal-sftp-path"]';
      const point = await main("(()=>{const b=("+q(pathSelector)+").getBoundingClientRect();return [Math.round(b.right-3),Math.round(b.y+b.height/2)]})()");
      xkeys("windowraise",xid,"windowfocus","--sync",xid,"mousemove","--window",xid,...point,"click","--repeat","2","--delay","60","1");
      await until("actual SFTP path field has focus", () => main("document.activeElement.matches('[data-section=terminal-sftp-path] input')"));
      xkeys("key","ctrl+a","type","--clearmodifiers","--",remotePath);
      await until("typed remote path", () => main("document.activeElement.value==="+JSON.stringify(remotePath)));
      xkeys("key","Return");
      await until("remote-only marker opened by actual path input", () => main("[...document.querySelectorAll('[data-section=terminal-sftp-panel]')].some(p => p.innerText.includes('forwarded-files-proof') && !p.innerText.includes('only-on-remote'))"));
      assert.equal(exec("cat",remotePath+"/forwarded-files-proof"),"forwarded");
      if (process.env.NETCATTY_TOOLS_FORWARDED_SAVE === "1") {
        const txt = remotePath + "/peer-draft.txt";
        exec("sh", "-ec", 'printf remote-before > "$1" && chown nctclone "$1"', "sh", txt);
        // The directory was opened before the extra file existed.
        const refresh = "[...document.querySelectorAll('[data-section=terminal-sftp-panel] button')].find(n=>n.querySelector('.lucide-refresh-cw')&&n.getBoundingClientRect().width)";
        await mouse(main, refresh);
        const row = text('[data-section=terminal-sftp-panel] span', 'peer-draft.txt');
        await menu(main, row, "Edit");
        const editor="window.monaco?.editor.getEditors().find(e=>{const n=e.getDomNode(),r=n?.getBoundingClientRect();return r?.width&&n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2));})";
        await until("actual context editor read remote bytes",async()=>await main(editor+"?.getValue()")==="remote-before");
        await main(editor+".focus()");
        xkeys("key","ctrl+a");
        xkeys("type","--clearmodifiers","--","formal-moved-write");
        await until("actual context editor contains draft",async()=>await main(editor+"?.getValue()")==="formal-moved-write");
        xkeys("key","ctrl+s");
        await until("remote SSH saved one editor gesture",()=>exec("cat",txt)==="formal-moved-write");
        console.log("Moved formal editor used SSH saved bytes",exec("cat",txt));
      }
      console.log("Moved Notes → SFTP used SSH and path input Enter opened",remotePath,"remote-only marker, real SFTP channels",beforeFiles,count("subsystem 'sftp'"));
    }
    await prove(peer, "after" + mode, win);
    if (mode === "Copy") await peer("window.close();true");else await mouse(peer, q("button[aria-label=Close]"));
    if (mode === "Move") await until("source tab restored", async () => (await tabs(main)).includes(id));
  }
};
