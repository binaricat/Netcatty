const assert = require("node:assert/strict");
const {execFileSync, spawn} = require("node:child_process");
const {once} = require("node:events");
const net = require("node:net");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function testProtocolLogin({main, until, pid}, mode, serial = false) {
  const snippets = ["paste", "lineDelay"].includes(mode);
  const history = ["historyRun", "historyInsert", "historyRunDetail", "historyInsertDetail"].includes(mode);
  const lineTakeover = serial && mode === "lineTakeover";
  assert(snippets || history || lineTakeover || ["control", "manual", "compose"].includes(mode));
  let pty;
  const clients = [];
  const server = net.createServer(socket => {
    const stream = {socket, bytes:Buffer.alloc(0), port:socket.remotePort};
    clients.push(stream);
    socket.on("error", () => {});
    socket.on("data", chunk => { stream.bytes = Buffer.concat([stream.bytes, chunk]); });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  try {
    const port = server.address().port;
    const host = {id:"snippet-login", label:"Snippet protocol fixture", protocol:"telnet",
      hostname:"127.0.0.1", username:"saved-user", password:"fixture-secret", port, telnetPort:port,
      telnetUsername:"saved-user", telnetPassword:"fixture-secret", os:"linux", tags:[]};
    if (serial) {
      pty = spawn("python3", ["-u", "-c", [
        "import os, pty, select, socket, sys, tty",
        "master, slave = pty.openpty()",
        "tty.setraw(slave)",
        "sock = socket.create_connection(('127.0.0.1', int(sys.argv[1])))",
        "print(os.ttyname(slave), flush=True)",
        "while True:",
        " for fd in select.select([master,sock],[],[])[0]:",
        "  data = os.read(master,65536) if fd == master else sock.recv(65536)",
        "  if not data: sys.exit(0)",
        "  if fd == master: sock.sendall(data)",
        "  else: os.write(master,data)",
      ].join("\n"), String(port)]);
      const [path] = await once(pty.stdout, "data");
      host.protocol = "serial";
      host.serialConfig = {path:path.toString().trim(), baudRate:115200, dataBits:8, stopBits:1, parity:"none", flowControl:"none"};
      if (lineTakeover) host.serialConfig.lineMode = true;
      assert.match(host.serialConfig.path, /^\/dev\/pts\/\d+$/);
    }
    const snippet = {id:"send", label:"Send two lines", command:"first\nsecond", shortkey:"Ctrl + Shift + F9",
      multiLineRunMode:mode === "lineDelay" ? "lineDelay" : "paste", order:0};
    const settings = {netcatty_hosts_v1:[host], netcatty_snippets_v1:[snippet]};
    if (history) settings.netcatty_shell_history_v1 = [{
      id:"global-record", hostId:host.id, hostLabel:host.label, sessionId:"previous-session",
      command:"history-proof", timestamp:Date.now()-60000,
    }];
    await until("Vault mounted", () => main("!!document.querySelector('[data-tab-id=vault]')"));
    await main(`for(const [k,v] of Object.entries(${JSON.stringify(settings)})) localStorage.setItem(k,JSON.stringify(v)); localStorage.setItem('netcatty_hotkey_scheme_v1','pc'); location.reload(); true`);
    const xdo = (...args) => execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();
    const xid = await until("Electron X11 window", () => xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split("\n")[0]);
    xdo("windowraise", xid, "windowfocus", "--sync", xid);
    const key = chord => xdo("key", "--clearmodifiers", chord);
    async function click(name, selector) {
      const p = await until(name, () => main(`(() => {
        const node=${selector}; if (!node) return;
        const r=node.getBoundingClientRect(), x=r.x+r.width/2, y=r.y+r.height/2;
        return r.width && r.height && node.contains(document.elementFromPoint(x,y)) && [Math.round(x),Math.round(y),r.width,r.height];
      })()`));
      if (history) console.log(name, "center and size", p);
      xdo("mousemove", "--window", xid, ...p.slice(0,2), "click", "1");
    }
    const hostLabel = "[...document.querySelectorAll('[data-host-id=snippet-login] span')].find(n=>n.textContent==='Snippet protocol fixture')";
    await click("saved protocol host", hostLabel);
    await until("server connected", () => clients.length === 1);
    if (serial) {
      await until("serial device opened in Electron", () => {
        const fs = require("node:fs");
        const children = execFileSync("ps", ["-o","pid=","--ppid",String(pid)], {encoding:"utf8"}).trim().split(/\s+/);
        return [pid, ...children].some(child => {
          const dir = "/proc/" + child + "/fd";
          try { return fs.readdirSync(dir).some(fd => {
            try { return fs.readlinkSync(dir + "/" + fd) === host.serialConfig.path; }
            catch { return false; }
          }); } catch { return false; }
        });
      });
    }
    const screens = "[...document.querySelectorAll('.xterm-screen')].filter(n=>n.offsetWidth && n.getBoundingClientRect().x>=0)";
    await click("source terminal", screens+"[0]");
    if (lineTakeover) {
      xdo("type", "--clearmodifiers", "--", "draft");
      clients[0].socket.write("\r\nUsername: ");
      await delay(1800);
      assert.equal(clients[0].bytes.length, 0);
      key("Return");
      await until("submitted draft at the serial device", () => clients[0].bytes.length >= 6);
      assert.equal(clients[0].bytes.toString("latin1"), "draft\r");
      console.log("Serial buffered takeover cancelled auto-login before any wire data; Enter sent only the draft");
      return;
    }
    let before = "";
    if (snippets) {
      if (!serial) {
        key("ctrl+shift+d");
        await until("second TCP connection after Split", () => clients.length === 2);
        await click("Enable Broadcast Mode", "[...document.querySelectorAll('button[aria-label=\"Enable Broadcast Mode\"]')].find(n=>n.offsetWidth)");
        await click("source terminal in split", screens+"[0]");
      }
      key("ctrl+shift+F9");
      before = serial ? (mode === "paste" ? "first\nsecond\r" : "first\rsecond\r") : "first\r\nsecond\r\n";
    } else if (history) {
      const button = label => `[...document.querySelectorAll("button")].find(n=>{const r=n.getBoundingClientRect(); return r.width && n.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)) &&
        [n.getAttribute("aria-label"),n.title,n.textContent.trim()].includes(${JSON.stringify(label)})})`;
      await click("Scripts toolbar", button("Scripts"));
      await click("History sidebar tab", button("History"));
      await click("Global history tab", button("Global"));
      const detail = mode.endsWith("Detail");
      const run = mode.startsWith("historyRun");
      const action = run ? "Run in terminal" : "Paste to terminal";
      if (detail) {
        await click("expand history entry", "[...document.querySelectorAll('span,div')].find(n=>n.offsetWidth && !n.children.length && n.textContent==='history-proof')");
      }
      const selector = detail ? '[data-section="history-detail"] button' : 'button';
      await click("History "+action,`[...document.querySelectorAll('${selector}')].find(n=>n.offsetWidth && n.getAttribute('aria-label')===${JSON.stringify(action)})`);
      before = run ? (serial ? "history-proof\r" : "history-proof\r\n") : "history-proof";
    } else if (mode === "compose") {
      await click("Compose Bar", "[...document.querySelectorAll('button[aria-label=\"Compose Bar\"]')].find(n=>n.offsetWidth)");
      await click("Compose editor", "[...document.querySelectorAll('textarea')].find(n=>n.offsetWidth && !n.classList.contains('xterm-helper-textarea'))");
      xdo("type", "--clearmodifiers", "--", "compose-proof");
      key("Return");
      before = serial ? "compose-proof\r" : "compose-proof\r\n";
    } else if (mode === "manual") {
      xdo("type", "--clearmodifiers", "--", "manual");
      before = "manual";
    }
    const ending = serial ? "\r" : "\r\n";
    const user = "saved-user" + ending;
    const password = "fixture-secret" + ending;
    // This silent loopback server sends no IAC commands, so it expects no negotiation replies.
    await until("command bytes at each endpoint", () => clients.every(c=>c.bytes.includes(before)));
    for (const c of clients) c.socket.write("\r\nUsername: ");
    if (mode === "manual") {
      await delay(2200);
    } else {
      await until("automatic username at every endpoint", () => clients.every(c=>c.bytes.includes(user)));
      for (const c of clients) c.socket.write("\r\nPassword: ");
      await until("automatic password at every endpoint", () => clients.every(c=>c.bytes.includes(password)));
    }
    for (const c of clients) {
      const raw = c.bytes.toString("latin1");
      console.log(mode,serial ? host.serialConfig.path : "TCP "+c.port,"raw",JSON.stringify(raw));
      const expected = before + (mode === "manual" ? "" : user + password);
      assert.equal(raw, expected);
    }
  } finally {
    if (pty) pty.kill();
    for (const c of clients) c.socket.destroy();
    await new Promise(resolve => server.close(resolve));
  }
};
