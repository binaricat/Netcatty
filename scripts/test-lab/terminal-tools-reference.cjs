const assert = require("node:assert/strict"),
  fs = require("node:fs"),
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
  delay
}) => {
  const role = s => text('[role=menuitem]', s),
    selector = s => 'document.querySelector(' + JSON.stringify(s) + ')';
  const overflowTrigger = "[...document.querySelectorAll('[data-section=terminal-toolbar] [data-toolbar-overflow-trigger]')].find(b=>b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth && b.offsetWidth)";
  const overflowRow = label => "[...document.querySelectorAll('[data-section=terminal-toolbar-menu] button')].find(b=>b.innerText.trim()===" + JSON.stringify(label) + ")";
  async function setSftpPlacement(placement) {
    // Load an existing toolbar preference, then exercise the physical controls it exposes.
    await main(`(() => {
      const key = 'netcatty_terminal_toolbar_layout_v1';
      const layout = JSON.parse(localStorage.getItem(key) || '{}');
      layout.order ??= [];
      layout.placement = { ...layout.placement, sftp: ${JSON.stringify(placement)} };
      localStorage.setItem(key, JSON.stringify(layout));
      window.dispatchEvent(new StorageEvent('storage', { key }));
    })()`);
    const visibleInline = "[...document.querySelectorAll('[data-section=terminal-toolbar] button')].some(b=>b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth && b.offsetWidth && ['Open SFTP','Available after connect'].includes(b.ariaLabel))";
    await until("SFTP layout " + placement, async () => (await main(visibleInline)) === (placement === "show"));
  }
  const shellLog = () => execFileSync("docker", ["exec", spec.container, "cat", "/tmp/remote-copy-sshd.log"], {
    encoding: "utf8"
  });
  async function open(id) {
    await press(selector('[data-tab-id=vault]'));
    const xy = await until("saved " + id, () => main("(()=>{const r=document.querySelector('[data-host-id=" + id + "]')?.getBoundingClientRect();return r?.width && [r.x+r.width/2,r.y+r.height/2].map(Math.floor)})()"));
    xdo("mousemove", "--window", xid, ...xy, "click", "--repeat", "2", "--delay", "80", "1");
    await until("active terminal " + id, () => main("[...document.querySelectorAll('.xterm-screen')].some(n=>n.getBoundingClientRect().x>=0 && n.getBoundingClientRect().x<innerWidth && n.getBoundingClientRect().width>0)"));
  }
  async function canvas() {
    const point = await until("visible terminal", () => main("(()=>{const e=[...document.querySelectorAll('.xterm-screen')].find(n=>n.getBoundingClientRect().x>=0 && n.getBoundingClientRect().x<innerWidth && n.getBoundingClientRect().width);if(!e)return;const b=e.getBoundingClientRect();return [Math.floor(b.x+45),Math.floor(b.y+80)]})()"));
    xdo("mousemove", "--window", xid, ...point, "click", "3");
    await until("terminal context menu", () => main("!!document.querySelector('[role=menuitem]')"));
    return main("[...document.querySelectorAll('[role=menuitem]')].map(n=>n.innerText.trim())");
  }
  async function report(kind, sftp, browser) {
    const menu = await canvas();
    assert.equal(menu.includes("Open SFTP"), sftp, kind + " " + JSON.stringify(menu));
    assert.equal(menu.includes("Open Browser"), browser, kind);
    const toolbar = await main("[...document.querySelectorAll('button[aria-label]')].filter(n=>n.getBoundingClientRect().x>=0 && n.getBoundingClientRect().x<innerWidth && n.getBoundingClientRect().width && ['Open SFTP','Open Browser','Available after connect'].includes(n.ariaLabel)).map(n=>[n.ariaLabel,n.disabled])");
    assert.equal(toolbar.some(([name, disabled]) => name === "Open SFTP" && !disabled), sftp, kind);
    assert.equal(toolbar.some(([name, disabled]) => name === "Open Browser" && !disabled), browser, kind);
    if (kind === "disconnected SSH") assert(toolbar.some(([name, disabled]) => name === "Available after connect" && disabled));
    const layout = await main(`[...document.querySelectorAll('[role=menuitem]')].filter(item => ['Open SFTP','Open Browser'].includes(item.innerText.trim())).map(item => {
      const rect=item.getBoundingClientRect(), icon=item.querySelector('svg');
      return [item.innerText.trim(), rect.height, getComputedStyle(item).fontSize, icon.getBoundingClientRect().width, icon.classList.value, item.previousElementSibling?.role];
    })`);
    for (const [label, height, size, icon, classes, separator] of layout) {
      assert.equal(height, 32);
      assert.equal(size, "14px");
      assert.equal(icon, 14);
      assert(classes.includes(label === "Open SFTP" ? "lucide-folder-input" : "lucide-earth"));
      assert.equal(separator, "separator");
    }
    console.log(kind, "physical menu row / font / icon", layout);
    console.log(kind, "canvas", menu.filter(s => s.includes("SFTP") || s.includes("Browser")), "toolbar", toolbar);
  }
  async function dismiss() {
    xdo("key", "Escape");
    await until("menu closed", () => main("!document.querySelector('[role=menuitem]')"));
  }
  if (!spec.mixed) {
    await open("tools-local");
    await until("local PTY connected", () => main("!![...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].find(n=>n.getBoundingClientRect().x>=0&&n.getBoundingClientRect().x<innerWidth&&n.getBoundingClientRect().width)"));
    await report("local", true, true);
    await dismiss();
    await open("tools-telnet");
    await until("ready Telnet", () => main("!![...document.querySelectorAll('[aria-label=\"Open SFTP\"]')].find(b=>b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth && b.getBoundingClientRect().width&&!b.disabled)"));
    await report("telnet", true, false);
    await dismiss();
    const telnetCanvas = await main("(()=>{const r=[...document.querySelectorAll('.xterm-screen')].map(n=>n.getBoundingClientRect()).find(r=>r.width&&r.x>=0&&r.x<innerWidth);return [r.x+40,r.y+70].map(Math.floor)})()");
    xdo("mousemove", "--window", xid, ...telnetCanvas, "click", "1");
    xdo("type", "--", "telnet-physical");
    xdo("key", "Return");
    await until("physical Telnet input received", () => fs.existsSync(spec.telnet) && fs.readFileSync(spec.telnet).includes("telnet-physical"));
    if (spec.serialCase) {
      await open("serial-tools");
      await until("serial toolbar connected",()=>main("!![...document.querySelectorAll('[aria-label=Disconnect]')].find(b=>b.offsetWidth && !b.disabled && b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth)"));
      await report("serial",false,false); await dismiss();
      const serialCanvas = await main("(()=>{const r=[...document.querySelectorAll('.xterm-screen')].map(n=>n.getBoundingClientRect()).find(r=>r.width&&r.x>=0&&r.x<innerWidth);return [r.x+40,r.y+70].map(Math.floor)})()");
      xdo("mousemove","--window",xid,...serialCanvas,"click","1");xdo("type","--","serial-physical");xdo("key","Return");
    }
    await open("tools-ssh");
    if ((await until("known host dialog or connection", async () => shellLog().includes("Starting session: shell") ? "ready" : (await main("document.body.innerText.includes('Trust')||document.body.innerText.includes('Add and continue')")) ? "verify" : null)) === "verify") {
      await press("[...document.querySelectorAll('button')].find(b=>/Trust|Add and continue/i.test(b.innerText)&&b.getBoundingClientRect().x>=0)");
    }
    await until("SSH shell", () => shellLog().includes("Starting session: shell"));
    await report("ssh", true, true);
    await press(role("Open SFTP"));
    await until("remote marker", () => main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes('only-on-remote')"));
    assert(shellLog().includes("subsystem 'sftp'"));
    console.log("context SFTP opened a real subsystem and remote marker");
    await setSftpPlacement("collapse");
    await press(overflowTrigger);
    await press(overflowRow("Open SFTP"));
    await until("same SSH collapsible action closes side panel", () => main("!document.querySelector('[data-section=terminal-sftp-panel]')"));
    await press(overflowTrigger);
    await press(overflowRow("Open SFTP"));
    await until("collapsed SSH action lists remote files", () => main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes('only-on-remote')"));
    await canvas();
    await press(role("Open Browser"));
    await until("Browser panel", () => main("document.querySelector('[data-section=host-browser-panel]')?.dataset.browserHostId==='tools-ssh'"));
    await canvas();
    await press(role("Open Browser"));
    await until("Browser remains open", () => main("document.querySelector('[data-section=host-browser-panel]')?.dataset.browserHostId==='tools-ssh'"));
    console.log("Browser reopening kept tools-ssh selected");
    const disconnect = '[...document.querySelectorAll("button")].find(b=>b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth && b.getBoundingClientRect().width && (b.ariaLabel==="Disconnect" || b.querySelector("svg.lucide-unplug")))';
    await press(disconnect);
    await press(overflowTrigger);
    await until("collapsed SFTP disabled after disconnect", () => main("(" + overflowRow("Available after connect") + ")?.disabled"));
    console.log("collapsed toolbar opened and closed SSH files and was disabled after disconnect");
    await press(overflowTrigger);
    await setSftpPlacement("show");
    await until("SSH toolbar disabled", () => main("!![...document.querySelectorAll('[aria-label=\"Available after connect\"]')].find(b=>b.getBoundingClientRect().x>=0 && b.getBoundingClientRect().x<innerWidth && b.getBoundingClientRect().width&&b.disabled)"));
    await report("disconnected SSH", false, true);
    await dismiss();
    return;
  }
  const splitId = "ws-lab",
    origin = "tools-left",
    peer = "tools-right";
  const ssh = spec.hosts[0],
    local = spec.hosts[2];
  const sess = (h, id) => ({
    id,
    hostId: h.id,
    hostLabel: h.label,
    hostname: h.hostname,
    username: h.username,
    workspaceId: splitId,
    protocol: h.protocol,
    port: h.port,
    localShell: h.localShell,
    localShellArgs: h.localShellArgs,
    localStartDir: h.localStartDir,
    status: "disconnected",
    restoreState: "restored-disconnected"
  });
  const restore = {
    version: 1,
    savedAt: Date.now(),
    activeTabId: splitId,
    tabOrder: ["vault", splitId],
    sessions: [sess(ssh, origin), sess(local, peer)],
    workspaces: [{
      id: splitId,
      title: "Tool owners",
      viewMode: "split",
      focusedSessionId: peer,
      root: {
        type: "split",
        id: "tools-root",
        direction: "horizontal",
        sizes: [.5, .5],
        children: [origin, peer].map(id => ({
          type: "pane",
          id: "leaf-" + id,
          sessionId: id
        }))
      }
    }]
  };
  await main("localStorage.setItem('netcatty_session_restore_v1'," + JSON.stringify(JSON.stringify(restore)) + ");localStorage.setItem('netcatty_restore_previous_session_v1','true');true");
  await main.send("Page.enable", {});
  const {
    identifier
  } = await main.send("Page.addScriptToEvaluateOnNewDocument", {
    source: "if(location.protocol==='app:'){localStorage.setItem('netcatty_session_restore_v1'," + JSON.stringify(JSON.stringify(restore)) + ");localStorage.setItem('netcatty_restore_previous_session_v1','true');}"
  });
  await main("location.reload();true");
  const paneSel = id => "[data-section=terminal-split-pane][data-session-id=" + id + "]:not([inert])";
  const paneExpr = id => selector(paneSel(id));
  await until("mixed workspace restored", () => main("!!(" + paneExpr(origin) + ") && !!(" + paneExpr(peer) + ")"));
  await main.send("Page.removeScriptToEvaluateOnNewDocument", {
    identifier
  });
  const point = async (id, button) => {
    const [x, y] = await main("(()=>{const b=(" + paneExpr(id) + ").querySelector('.xterm-screen').getBoundingClientRect();return [b.x+40,b.y+90].map(Math.floor)})()");
    xdo("mousemove", "--window", xid, x, y, "click", button);
  };
  const toolbar = id => paneExpr(id) + ".querySelector('[aria-label=\"Open SFTP\"]')";
  async function clickTool(expr) {
    const xy = await until("toolbar button center is interactive", () => main("(()=>{const b=(" + expr + ");if(!b)return;const r=b.getBoundingClientRect(),x=Math.floor(r.x+r.width/2),y=Math.floor(r.y+r.height/2);return b.contains(document.elementFromPoint(x,y))&&[x,y]})()"));
    xdo("mousemove", "--window", xid, ...xy, "click", "1");
  }
  const focused = id => main("(" + paneExpr(id) + ")?.dataset.focused==='true'");
  if ((await until("SSH prompt or accepted shell", async () => shellLog().includes("Starting session: shell") ? "ready" : (await main("document.body.innerText.includes('Add and continue')")) ? "verify" : null)) === "verify") await press("[...document.querySelectorAll('button')].find(b=>b.innerText==='Add and continue'&&b.getBoundingClientRect().x>=0)");
  await until("both SSH and local ready", () => main("!!(" + toolbar(origin) + ") && !(" + toolbar(origin) + ").disabled && !!(" + toolbar(peer) + ") && !(" + toolbar(peer) + ").disabled"));
  await point(peer, 1);
  xdo("type", "--delay", "5", "--", "cd '" + local.localStartDir + "' && printf '\\033]7;file://localhost%s\\007' \"$PWD\" && echo real-local > '" + spec.marker + "'");
  xdo("key", "Return");
  await until("local pane received input with focus", async () => fs.existsSync(spec.marker) && (await focused(peer)));
  await point(origin, 3);
  await press(role("Open SFTP"));
  await until("remote endpoint under clicked nonfocused SSH", () => main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText.includes('only-on-remote')"));
  assert(await focused(origin));
  console.log("mixed workspace focused local PTY -> right click SSH -> remote SFTP listed", origin);
  const sftp = () => main("document.querySelector('[data-section=terminal-sftp-panel]')?.innerText ?? null");
  await clickTool(toolbar(peer));
  await until("toolbar focuses local then closes single SFTP", async () => (await focused(peer)) && (await sftp()) === null);
  await clickTool(toolbar(peer));
  await until("local toolbar opens local files", async () => (await sftp())?.includes(spec.homeMarker) && !(await sftp()).includes("only-on-remote"));
  console.log("local toolbar focused its pane and closed visible SFTP; reopening listed the local home");
  await point(origin, 3);
  await until("mixed canvas menu", () => main("!!document.querySelector('[role=menuitem]')"));
  await until("right mouse-down focuses SSH and rebinds visible SFTP", async () => (await focused(origin)) && (await sftp())?.includes("only-on-remote"));
  await press(role("Open SFTP"));
  await until("canvas command closes same SFTP", async () => (await sftp()) === null);
  await clickTool(toolbar(origin));
  await until("SSH again", async () => (await sftp())?.includes('only-on-remote'));
  await clickTool(toolbar(origin));
  await until("same endpoint closes", async () => (await sftp()) === null);
  await point(origin, 3);
  await press(role("Open Browser"));
  await until("remote Browser selected", () => main("document.querySelector('[data-section=host-browser-panel]')?.dataset.browserHostId==='tools-ssh'"));
  assert(await focused(origin));
  await press(paneExpr(peer) + ".querySelector('[aria-label=\"Open Browser\"]')");
  await until("local Browser selected", () => main("[...document.querySelectorAll('[data-section=host-browser-panel]')].some(n=>n.dataset.browserHostId==='tools-local' && n.getBoundingClientRect().x>=0 && n.getBoundingClientRect().width)"));
  assert(await focused(peer));
  console.log("canvas/toolbar Browser selected originating SSH/local hosts, second open stayed open");
};
