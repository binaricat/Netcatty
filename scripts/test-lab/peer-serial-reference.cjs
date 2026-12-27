const assert = require("node:assert/strict");
const {spawn,execFileSync} = require("node:child_process");
const {once} = require("node:events");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function peerSerialReference({main,attach,until,pid}) {
  const charset = process.env.NETCATTY_SERIAL_CHARSET || "utf-8";
  assert(["utf-8", "gb18030"].includes(charset));
  const wireEncoding = charset === "gb18030" ? "latin1" : "utf8";
  const glyph = charset === "gb18030" ? "\xd6\xd0" : "中";
  const glyphLength = Buffer.byteLength(glyph, wireEncoding);
  const helper = spawn("python3", ["-u","-c",[
    "import os, pty, select, sys, tty",
    "master, slave = pty.openpty()",
    "tty.setraw(slave)",
    "print(os.ttyname(slave),file=sys.stderr,flush=True)",
    "while True:",
    " for fd in select.select([master,0],[],[])[0]:",
    "  data = os.read(fd,65536)",
    "  if not data: sys.exit(0)",
    "  os.write(1 if fd == master else master,data)",
  ].join("\n")],{stdio:["pipe","pipe","pipe"]});
  let wire = "";
  let received = Buffer.alloc(0);
  helper.stdout.on("data", chunk => {
    received = Buffer.concat([received, chunk]);
    wire = received.toString(wireEncoding);
  });
  try {
    const [path] = await once(helper.stderr,"data");
    const port = path.toString().trim();
    assert.match(port,/^\/dev\/pts\/\d+$/);
    const host = {id:"window-serial",label:"Serial ownership",hostname:"localhost",protocol:"serial",username:"",
      startupCommand:"SERIAL_WINDOW_START",serialConfig:{path:port,baudRate:115200,dataBits:8,stopBits:1,parity:"none",flowControl:"none"},
      os:"linux",tags:[]};
    const scenario = process.env.NETCATTY_SERIAL_INPUT;
    const lineMode = scenario === "line";
    const charMode = scenario === "char";
    const copyChar = scenario === "copy-char";
    const backspaceSource = process.env.NETCATTY_SERIAL_BACKSPACE_SOURCE || "device";
    const editable = process.env.NETCATTY_SERIAL_SNIPPET_TAIL === "1";
    const history = process.env.NETCATTY_SERIAL_HISTORY_TAIL === "1";
    const groups = [];
    const snippets = [];
    if (scenario) Object.assign(host.serialConfig, {lineMode, localEcho: true});
    if (charMode || copyChar) {
      host.charset = charset;
      Object.assign(host.serialConfig, {byteOrientedBackspace:true,backspaceBehavior:"ctrl-h"});
      if (backspaceSource !== "device") {
        host.group = "Lab/Board";
        groups.push({path:"Lab",backspaceBehavior:"ctrl-h"});
        if (backspaceSource === "group") delete host.serialConfig.backspaceBehavior;
        else {
          assert.equal(backspaceSource, "legacy-default");
          host.serialConfig.backspaceBehavior = "default";
        }
      }
      if (editable) snippets.push({id:"tail",label:"Editable CJK",shortkey:"Ctrl + Shift + F9",command:"中",noAutoRun:true});
    }
    const classFor = (selector)=>`document.querySelector(${JSON.stringify(selector)})`;
    const xdo = (...args)=>execFileSync("xdotool",args.map(String),{encoding:"utf8"}).trim();
    async function click(page, selector, button="left") {
      const [x,y]=await until("visible "+selector,()=>page(`(()=>{const e=${selector};if(!e)return;const r=e.getBoundingClientRect();return r.width&&r.height&&[r.x+r.width/2,r.y+r.height/2]})()`));
      for (const type of ["mousePressed","mouseReleased"]) await page.send("Input.dispatchMouseEvent",{type,x,y,button,clickCount:1});
    }
    async function send(page,label) {
      await click(page,classFor(".xterm-screen"));
      await page.send("Input.insertText",{text:label});
      for(const type of ["keyDown","keyUp"]) await page.send("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      await until("serial received "+label,()=>wire.includes(label+"\r"));
    }
    const terminalTabs=page=>page("[...document.querySelectorAll('[data-tab-id]')].map(e=>e.dataset.tabId).filter(id=>!['vault','sftp'].includes(id))");
    async function menu(page,id,item) {
      await click(page,classFor(`[data-tab-id="${id}"]`),"right");
      await click(page,`[...document.querySelectorAll('[role=menuitem]')].find(e=>e.innerText.trim()===${JSON.stringify(item)})`);
    }
    await until("Vault",()=>main("!!document.querySelector('[data-tab-id=vault]')"));
    if (process.env.NETCATTY_SERIAL_FORM) {
      return await require("./serial-form-reference.cjs")({
        mode: process.env.NETCATTY_SERIAL_FORM, main, until, host, port, pid,
        wire: () => wire, classFor, click, xdo, terminalTabs,
      });
    }
    if (lineMode) await main("localStorage.setItem('netcatty_term_settings_v1', JSON.stringify({confirmBeforeMultilinePaste: true})); true");
    if (charMode || copyChar) await main(`localStorage.setItem('netcatty_snippets_v1',${JSON.stringify(JSON.stringify(snippets))}); localStorage.setItem('netcatty_group_configs_v1',${JSON.stringify(JSON.stringify(groups))}); true`);
    if (history) await main(`localStorage.setItem('netcatty_shell_history_v1', JSON.stringify([{id:"row",hostId:"local-shell",hostLabel:"Bash",sessionId:"local-shell",timestamp:Date.now(),command:"中"}])); true`);
    await main(`localStorage.setItem("netcatty_close_to_tray_v1","false");localStorage.setItem("netcatty_hosts_v1",${JSON.stringify(JSON.stringify([host]))});location.reload();true`);
    await until("saved serial",()=>main("!!document.querySelector('[data-host-id=window-serial]')"));
    const mainWindow = xdo("search","--all","--onlyvisible","--pid",pid,"--name","^Vaults$").split(/\s+/)[0];
    await click(main,"[...document.querySelectorAll('[data-host-id=window-serial] span')].find(e=>e.textContent.trim()==='Serial ownership')");
    const sid = await until("source tab",async()=>(await terminalTabs(main))[0]);
    await until("initial serial startup command",()=>wire.includes(host.startupCommand));
    if (lineMode || charMode) {
      await click(main,classFor(".xterm-screen"));
      xdo("windowraise",mainWindow,"windowfocus","--sync",mainWindow);
      const key = k => xdo("key","--clearmodifiers",k);
      const type = t => xdo("type","--clearmodifiers","--delay","15","--",t);
      await delay(250);
      if (history) {
        const button = name => `[...document.querySelectorAll('button')].find(e=>{const r=e.getBoundingClientRect(); return r.width && e.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)) && [e.textContent.trim(),e.getAttribute('aria-label'),e.title].includes(${JSON.stringify(name)})})`;
        await click(main, button("Scripts"));
        await click(main, button("History"));
        await click(main, button("Global"));
        await click(main, "[...document.querySelectorAll('span,div')].find(n=>n.offsetWidth && !n.children.length && n.textContent==='中')");
        const start = wire.length;
        await click(main, classFor('[data-section="history-detail"] button[aria-label="Paste to terminal"]'));
        await until("History draft sent",()=>wire.slice(start)===glyph);
        key("BackSpace"); key("Return");
        const expected = glyph + "\x08".repeat(glyphLength) + "\r";
        await until("History draft erased by wire width",()=>wire.slice(start)===expected);
        console.log("editable History draft", Buffer.from(expected, wireEncoding).toString("hex"));
        return;
      }
      if (editable) {
        const results = [];
        for (const uncertain of [false, true]) {
          const start = wire.length;
          key("ctrl+shift+F9");
          await until("editable snippet sent",()=>wire.slice(start).includes(glyph));
          if (uncertain) {
            key("Left");
            key("ctrl+shift+F9");
            await until("second editable snippet",()=>wire.slice(start).split(glyph).length===3);
          }
          key("BackSpace");
          key("Return");
          await until("editable command submitted",()=>wire.slice(start).endsWith("\r"));
          results.push(wire.slice(start));
        }
        assert(results[0].endsWith("\x08".repeat(glyphLength)+"\r") && results[1].endsWith(glyph+"\x08\r"));
        console.log("editable CJK snippet known and moved cursor", results.map(item=>Buffer.from(item, wireEncoding).toString("hex")));
        return;
      }
      let start=wire.length;
      type("ab"); key("BackSpace"); type("c"); await delay(200);
      const typed=wire.slice(start);
      key("Return"); await delay(250);
      const submitted=wire.slice(start);
      start=wire.length;
      type("erase"); key("ctrl+u"); type("new");key("Return");await delay(250);
      const cleared=wire.slice(start);
      start=wire.length;
      type("discard");key("ctrl+c");type("fresh");key("Return");await delay(250);
      const interrupted=wire.slice(start);
      start=wire.length;
      await main("window.netcatty.writeClipboardText('中')");
      key("ctrl+shift+v");key("BackSpace");key("Return");await delay(250);
      const wide=wire.slice(start);
      const values=[typed,submitted,cleared,interrupted,wide];
      console.log(scenario,"wire hex before Enter / after Enter / Ctrl+U / Ctrl+C / CJK",values.map(x=>Buffer.from(x, wireEncoding).toString("hex")||"(empty)"));
      const bs = backspaceSource === "legacy-default" ? "\x7f" : "\x08";
      assert.deepEqual(values, lineMode ? ["","ac\r","new\r","\x03fresh\r","\r"] :
        ["ab"+bs+"c","ab"+bs+"c\r","erase\x15new\r","discard\x03fresh\r",glyph+bs.repeat(glyphLength)+"\r"]);

      async function paste(text, label) {
        await main(`window.netcatty.writeClipboardText(${JSON.stringify(text)})`);
        key("ctrl+shift+v");
        await click(main, `[...document.querySelectorAll('button')].find(e=>e.textContent.trim()===${JSON.stringify(label)} && e.offsetWidth)`);
      }
      if (lineMode) {
        start=wire.length;
        await paste("first\nsecond\ntail", "Send");
        await until("two submitted clipboard lines",()=>wire.slice(start)==="first\rsecond\r");
        key("Return");
        await until("clipboard draft submitted",()=>wire.slice(start)==="first\rsecond\rtail\r");
        start=wire.length;
        type("prefix");
        await paste("one\ntwo", "Send line by line");
        await until("paced clipboard lines",()=>wire.slice(start)==="prefixone\rtwo\r");
        console.log("Clipboard normal send retained a draft and paced send committed both lines");
      }

      if (process.env.NETCATTY_SERIAL_ECHO === "1") {
        helper.stdin.write("\x1b[2J\x1b[HECHO:");await delay(200);
        type("ab");key("BackSpace");type("c");key("Return");
        type("Z");key("ctrl+c");type("T");await delay(200);
        helper.stdin.write("|END");await delay(200);
        key("ctrl+shift+a");key("ctrl+shift+c");await delay(180);
        const selected=await main("window.netcatty.readClipboardText()");
        console.log("selected terminal text",JSON.stringify(selected.slice(-380)));
        const expected="ECHO:ac\nZT|END";
        assert(selected.includes(expected),expected);
      }
      return;
    }
    await send(main,"SERIAL_SOURCE");
    await menu(main,sid,"Copy Tab to New Window");
    const peer = await attach("#/session-window");
    const copy = await until("copied serial tab",async()=>(await terminalTabs(peer))[0]);
    assert.notEqual(copy,sid);
    const details = await until("second serial open refusal",async()=>{
      const text=await peer("document.body.innerText");
      return /busy|cannot lock|resource temporarily unavailable|lock port/i.exec(text)?.[0];
    });
    assert.equal(wire.split(host.startupCommand).length,2);
    await send(main,"SERIAL_STILL_OWNED");
    // Use a normal WM_DELETE_WINDOW for the source, exactly as in the GPUI reference.
    execFileSync("/usr/bin/python3",["-c","import sys;sys.path.insert(0,sys.argv[1]);from native_x11 import X11Window;w=object.__new__(X11Window);w.window=sys.argv[2];w.request_close()",__dirname,mainWindow]);
    await until("real source window closed",()=>!xdo("search","--all","--onlyvisible","--pid",pid,"--name",".*").split(/\s+/).includes(mainWindow));
    await delay(250);
    await menu(peer,copy,"Reconnect");
    await until("startup in retried independent serial window",()=>wire.split(host.startupCommand).length===3);
    if (copyChar) {
      await click(peer,classFor(".xterm-screen"));
      const start = wire.length;
      await peer.send("Input.insertText", {text:"中"});
      for (const [key, code] of [["Backspace", 8], ["Enter", 13]]) {
        for (const type of ["keyDown","keyUp"]) await peer.send("Input.dispatchKeyEvent", {type,key,code:key,windowsVirtualKeyCode:code});
      }
      const expected = glyph + "\x08".repeat(glyphLength) + "\r";
      await until("copied session still uses the configured charset and backspace",()=>wire.slice(start)===expected);
      console.log("copied serial session charset and backspace", Buffer.from(expected, wireEncoding).toString("hex"));
    }
    await send(peer,"SERIAL_PEER_OWNS_DEVICE");
    console.log("serial Linux PTY",port,"refusal",details,"initial and post-reconnect wire",JSON.stringify(wire));
  } finally {helper.stdin.end();}
};
