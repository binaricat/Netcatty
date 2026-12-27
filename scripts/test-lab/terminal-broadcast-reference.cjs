const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function verifyBroadcast({ main, until, tmp, pid }) {
  const groups = { single: ["solo"], groupA: ["first", "second"], groupB: ["third", "fourth"] };
  const ids = ["origin", "orphan", ...Object.values(groups).flat()];
  const sink = path.join(tmp, "receiver.bash");
  if (process.env.NETCATTY_BROADCAST_SENSITIVE === "1") fs.writeFileSync(path.join(tmp, "check-prompts"), "");
  if (process.env.NETCATTY_BROADCAST_INTERRUPTION === "1" || process.env.NETCATTY_BROADCAST_COMPOSE_COLLAPSE === "1") fs.writeFileSync(path.join(tmp,"check-membership"), "");
  fs.writeFileSync(sink, [
    "stty raw -echo",
    "if [[ \"$2\" == orphan && -f \"$1/check-prompts\" ]]; then",
    "  ( while [[ ! -f \"$1/ask\" ]] && kill -0 \"$$\"; do sleep 0.03; done",
    "    stty -echo </dev/tty; printf '\\r\\nPassword: '; touch \"$1/$2.secret\"",
    "    while [[ ! -f \"$1/ready\" ]] && kill -0 \"$$\"; do sleep 0.03; done",
    "    printf '\\r\\nready$ '; touch \"$1/$2.normal\" ) &",
    "fi",
    'if [[ -f "$1/check-membership" ]]; then echo "$$ $(tty)" >> "$1/$2.boots"; fi',
    "tty > \"$1/$2.tty\"",
    "printf 'ready %s\\r\\n' \"$2\"",
    "while IFS= read -r -N1 byte; do printf '%s' \"$byte\" >> \"$1/$2.rx\"; done",
  ].join("\n"));
  const sessions = ids.map(id => ({
    id, hostId: "host-" + id, hostLabel: id, hostname: "localhost", username: "",
    protocol: "local", localShell: "/bin/bash", localShellArgs: [sink, tmp, id],
    status: "disconnected", restoreState: "restored-disconnected",
    workspaceId: Object.keys(groups).find(key => groups[key].includes(id)),
  }));
  const pane = id => ({id: "pane-" + id, type: "pane", sessionId: id});
  const workspaces = Object.entries(groups).map(([id, members]) => ({
    id, title: id, viewMode: "split", focusedSessionId: members[0], focusSessionOrder: members,
    root: members.length === 1 ? pane(members[0]) : {
      id: id + "-split", type: "split", direction: "vertical", sizes: [0.5, 0.5], children: members.map(pane),
    },
  }));
  const tabOrder = ["vault", "origin", "orphan", ...Object.keys(groups), "sftp"];
  const payload = {version: 1, savedAt: Date.now(), activeTabId:"origin", tabOrder, sessions, workspaces};
  const settings = {
    netcatty_terminal_broadcast_password_bypass_v1: process.env.NETCATTY_BROADCAST_PASSWORD_BYPASS === "1",
    netcatty_term_settings_v1:{confirmBeforeMultilinePaste:true},
    netcatty_session_restore_v1: payload, netcatty_restore_previous_session_v1: true,
    netcatty_hosts_v1: sessions.map(x => ({id: x.hostId, label: x.id, hostname:x.hostname, protocol:"local",username:"", tags:[],os:"linux",localShell:x.localShell,localShellArgs:x.localShellArgs})),
  };
  const pacedSnippet = process.env.NETCATTY_SNIPPET_PACED === "broadcast";
  if (pacedSnippet) {
    for (const id of ["origin","orphan"]) {
      const rc = path.join(tmp,id+".bashrc");
      const arg = p => "'"+p.replaceAll("'","'\\''")+"'";
      fs.writeFileSync(rc, `tty > ${arg(path.join(tmp,id+".tty"))}\nnote(){ printf '%s:%d\\n' "$1" "$$" >> ${arg(path.join(tmp,id+".rx"))}; }\n`);
      const args = ["--noprofile","--rcfile",rc,"-i"];
      sessions.find(s=>s.id===id).localShellArgs=args;
      settings.netcatty_hosts_v1.find(h=>h.id==="host-"+id).localShellArgs=args;
    }
    settings.netcatty_snippets_v1 = [{id:"saved-paced",label:"Paced Bash",shortkey:"Ctrl + Shift + F9",
      multiLineRunMode:"lineDelay",command:["note first; sleep 5 && note uninterrupted",...Array.from({length:6},(_,i)=>"note later-"+(i+1))].join("\n")}];
  }
  await until("initial Vault render completed",()=>main('document.readyState==="complete" && Boolean(document.querySelector("[data-tab-id=vault]"))'));
  await main.send("Page.enable");
  await main.send("Page.addScriptToEvaluateOnNewDocument", {source: `for(const [k,v] of Object.entries(${JSON.stringify(settings)}))localStorage.setItem(k,JSON.stringify(v))`});
  await main.send("Page.reload");
  await until("visible restored tabs", () => main("Boolean(document.querySelector('[data-tab-id=origin]'))"));
  await until("seven independent operating system PTYs",()=>ids.every(id=>fs.existsSync(path.join(tmp,id+".tty"))));
  const devices=ids.map(id=>fs.readFileSync(path.join(tmp,id+".tty"),"utf8").trim());
  assert.equal(new Set(devices).size,7);
  console.log("Seven real Bash PTYs",Object.fromEntries(ids.map((id,i)=>[id,devices[i]])));
  const q = value => JSON.stringify(value);
  const tab = id => `document.querySelector('[data-tab-id="${id}"]')`;
  const inPane = (id, selector) => `document.querySelector('[data-session-id="${id}"] ${selector}')`;
  const buttonText = (selector, text) => `Array.from(document.querySelectorAll(${q(selector)})).find(e => e.innerText.trim().split("\\n")[0] === ${q(text)} && e.getBoundingClientRect().width > 0)`;
  async function click(selector, button = "left") {
    const point = await until("hittable " + selector, () => main(`(() => {
      const element = ${selector};
      if (!element) return;
      const rect = element.getBoundingClientRect();
      const x = rect.x + rect.width / 2, y = rect.y + rect.height / 2;
      const under = document.elementFromPoint(x,y);
      return rect.width && rect.height && element.contains(under) && {x,y};
    })()`));
    for (const type of ["mousePressed", "mouseReleased"]) {
      await main.send("Input.dispatchMouseEvent", {type, button, clickCount: 1, ...point});
    }
  }
  async function shortcut(id) {
    await click(inPane(id, ".xterm-screen"));
    for (const type of ["keyDown", "keyUp"]) {
      await main.send("Input.dispatchKeyEvent", {type, key:"V", code:"KeyV", windowsVirtualKeyCode:86, modifiers:10});
    }
  }
  async function paste(id, contents, route, decision) {
    await main(`window.netcatty.writeClipboardText(${q(contents)})`);
    assert.equal(await main("window.netcatty.readClipboardText()"), contents);
    if (route === "shortcut") {
      await shortcut(id);
    } else {
      await click(inPane(id, ".xterm-screen"), "right");
      await click(buttonText('[role="menuitem"]', "Paste"));
    }
    if (decision) {
      const button = buttonText('[role="dialog"] button', decision);
      if (process.env.NETCATTY_BROADCAST_PACED_MEMBERSHIP === "1" && contents.startsWith("pacedStep00")) {
        const geometry = await until("review footer geometry", () => main(`(()=>{
          const control = ${button};
          if (!control) return null;
          const dialog = control.closest('[role="dialog"]');
          return [dialog.offsetWidth, control.offsetWidth, control.offsetHeight];
        })()`));
        console.log("review width and Send line by line button", geometry);
      }
      await click(button);
    }
  }
  function received(id) {
    const file = path.join(tmp,id+".rx");
    return fs.existsSync(file) ? fs.readFileSync(file,"utf8") : "";
  }
  async function check(name, source, peers, route, decision) {
    const before = Object.fromEntries(ids.map(id => [id,received(id)]));
    const tokens = decision ? [name+"A",name+"B"] : [name];
    const expected = decision==="Cancel" ? [] : [source,...peers];
    await paste(source, tokens.join("\n"), route, decision);
    if (expected.length) await until("Bash receives " + name, () => expected.every(id => received(id).includes(tokens.at(-1))));
    await delay(280);
    const receipts = Object.fromEntries(ids.map(id => [id,received(id).slice(before[id].length)]));
    for (const id of ids) {
      for (const token of tokens) assert.equal(receipts[id].split(token).length - 1, expected.includes(id) ? 1 : 0, name+" "+id+" "+JSON.stringify(receipts));
    }
    console.log(name,source,route,decision || "direct",JSON.stringify(receipts));
  }
  async function toggle(source, fromEnabled) {
    const label = (fromEnabled ? "Disable" : "Enable") + " Broadcast Mode";
    await click(inPane(source, 'button[aria-label="'+label+'"]'));
  }
  if (pacedSnippet) {
    const xdo = (...args) => require("node:child_process").execFileSync("xdotool",args,{encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();
    await click(tab("origin"));
    await click(inPane("origin",".xterm-screen"));
    await toggle("origin",false);
    await click(inPane("origin",".xterm-screen"));
    // Record executed lines and the Bash PID for both physical terminals.
    const xid = await until("actual main X11 window",()=>xdo("search","--onlyvisible","--pid",String(pid),"--name",".*").split(/\s+/)[0]);
    xdo("windowraise",xid,"windowfocus","--sync",xid,"key","--clearmodifiers","ctrl+shift+F9");
    await until("first line reached both standalone PTYs",()=>["origin","orphan"].every(id=>received(id).includes("first")));
    const before = Object.fromEntries(ids.map(id=>[id,received(id)]));
    xdo("key","--clearmodifiers","ctrl+c");
    await delay(2100);
    xdo("type","--clearmodifiers","--delay","1","--","note manual");
    xdo("key","Return");
    await until("physical keys still reach both original PTYs",()=>["origin","orphan"].every(id=>received(id).includes("manual")));
    const after=Object.fromEntries(ids.map(id=>[id,received(id)]));
    console.log("Broadcast first",before,"after physical Ctrl+C",after);
    for (const id of ids) {
      assert.equal(after[id].includes("first"),["origin","orphan"].includes(id),id);
      assert(!after[id].includes("uninterrupted"),id+" finished an interrupted sleep");
      assert(!after[id].includes("later-"),id+" received stale lines: "+JSON.stringify(after[id]));
    }
    return;
  }
  if (process.env.NETCATTY_BROADCAST_COMPOSE_COLLAPSE === "1") {
    return require("./terminal-broadcast-compose-collapse-reference.cjs")({
      main, until, ids, click, tab, inPane, buttonText, paste, toggle, received,
      identity: id => fs.readFileSync(path.join(tmp, id + ".boots"), "utf8"),
    });
  }
  for (const [tabId, source, peers] of [
    ["origin", "origin", ["orphan"]],
    ["groupA", "first", ["second"]],
    ["groupB", "third", ["fourth"]],
  ]) {
    await click(tab(tabId));
    await check(tabId+"OFF",source,[],"context");
    await toggle(source,false);
    await check(tabId+"PASTE",source,peers,"context");
    await check(tabId+"SHORTCUT",source,peers,"shortcut");
    await check(tabId+"REVIEW",source,peers,"context","Send line by line");
    await check(tabId+"CANCEL",source,[],"shortcut","Cancel");
  }
  await click(tab("single"));
  await check("singleOFF","solo",[],"context");
  const canToggle = await main(`!!${inPane("solo",'button[aria-label="Enable Broadcast Mode"]')}`);
  if (canToggle) await toggle("solo",false);
  await check("singleONLY","solo",[],"shortcut");
  await click(tab("groupA"));
  await toggle("first",true);
  await check("firstDISABLED","first",[],"shortcut");
  await click(tab("groupB"));
  await check("secondSTILLENABLED","third",["fourth"],"shortcut");
  await click(tab("orphan"));
  await check("ordinarySTILLENABLED","orphan",["origin"],"shortcut");
  if (process.env.NETCATTY_BROADCAST_SENSITIVE === "1") {
    const bypass = process.env.NETCATTY_BROADCAST_PASSWORD_BYPASS === "1";
    async function prompt(id, isSecret) {
      fs.writeFileSync(path.join(tmp,isSecret?"ask":"ready"), "");
      await until("foreground Bash wrote prompt " + id, () => fs.existsSync(path.join(tmp,id+(isSecret?".secret":".normal"))));
      await delay(200);
    }
    await click(tab("origin"));
    await click(tab("orphan"));
    await prompt("orphan",true);
    await click(tab("origin"));
    await check("receiverSECRET","origin",bypass?["orphan"]:[],"context");
    await click(tab("orphan"));
    await check("senderSECRET","orphan",bypass?["origin"]:[],"shortcut");
    await prompt("orphan",false);
    await check("afterSECRET","orphan",["origin"],"context");
  }
  if (process.env.NETCATTY_BROADCAST_PACED_MEMBERSHIP === "1") {
    await click(tab("origin"));
    const lines = Array.from({length:16}, (_,i) => "pacedStep" + String(i).padStart(2,"0"));
    await paste("origin", lines.join("\n"),"context","Send line by line");
    await until("first paced chunk sent", () => received("orphan").includes(lines[0]));
    await click(tab("groupB"),"right");
    await click(buttonText('[role="menuitem"]',"Detach fourth"));
    await until("new ordinary tab exists", () => main(`!!${tab("fourth")}`));
    const atDetach = received("origin");
    assert(!atDetach.includes(lines.at(-1)), "detach must happen before the last paced write");
    await until("ordinary peer finishes sending", () => received("orphan").includes(lines.at(-1)));
    await delay(280);
    for(const id of ids) for(const line of lines) {
      assert.equal(received(id).split(line).length - 1, ["origin","orphan"].includes(id)?1:0, id + " " + line);
    }
    console.log("paced 16 lines", "detached after", lines.filter(x=>atDetach.includes(x)).length, "new ordinary fourth received zero");
  }
  if (process.env.NETCATTY_BROADCAST_INTERRUPTION === "1") {
    await require("./terminal-broadcast-interruption-reference.cjs")({
      main, until, ids, received, paste, click, tab, inPane, buttonText,
      identity: id => fs.readFileSync(path.join(tmp,id+".boots"),"utf8"),
    });
  }
};
