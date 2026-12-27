const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { setTimeout: delay } = require("node:timers/promises");
exports.seed = async (main, until, testWidths) => {
  const host = { hostname: "localhost", username: "", tags: [], os: "linux", protocol: "local", localShell: "/bin/bash" };
  const hosts = ["Red host", "Blue host", "Untouched"].map((name, i) => ({ ...host, id: ["red", "blue", "other"][i], label: name, tags: [["red", "blue", "other"][i]] }));
  if (testWidths) {
    hosts.push({id:"serial", label:"Serial fixture", protocol:"serial", hostname:"/dev/ttyS0", serialPort:"/dev/ttyS0", username:"", tags:[]});
    hosts.push({id:"ssh", label:"SSH fixture", protocol:"ssh", hostname:"127.0.0.1", username:"test", tags:[]});
  }
  for (const [key, v] of [["netcatty_hosts_v1", hosts], ["netcatty_groups_v1", ["A-only", "B-only"]]]) await main("localStorage.setItem(" + JSON.stringify(key) + "," + JSON.stringify(JSON.stringify(v)) + ");true");
  await main("location.reload();true");
  await until("source host in Vault", () => main("!!document.querySelector('[data-host-id=red]')"));
};
exports.run = async (first, attach, until, pid, open, src, vaultForWidths) => {
  const xdo = (...a2) => execFileSync("xdotool", a2.map(String), { encoding: "utf8" }).trim();
  const xid = (title) => until(title, () => xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split(/\s+/).find((i) => xdo("getwindowname", i) === title));
  const leftXid = await xid("Route check");
  assert((await open("openSessionInNewWindow", { title: "Tree peer", sourceSession: { ...src, id: "second", hostLabel: "Tree peer" }, localShellType: "posix" })).success);
  const second = await attach("#/session-window");
  const rightXid = await xid("Tree peer");
  xdo("windowmove", "--sync", leftXid, 5, 25);
  xdo("windowmove", "--sync", rightXid, 1450, 25);
  const query = (selector) => "document.querySelector(" + JSON.stringify(selector) + ")";
  const tree = '[data-section="terminal-host-tree-sidebar"]', toolbar = tree + ' [data-section="terminal-host-tree-toolbar"]';
  const shell = '[data-section="terminal-host-tree-sidebar-shell"]';
  const visible = (view) => view(query(shell) + "?.dataset.open==='true'");
  const widthKey = "netcatty_terminal_host_tree_width_v1";
  const stored = (v) => v("JSON.parse(localStorage.getItem(" + JSON.stringify(widthKey) + "))");
  const widths = async () => [await first(query(tree) + ".getBoundingClientRect().width"), await second(query(tree) + ".getBoundingClientRect().width")];
  async function click(view, expr, button = "left") {
    const pt = await until("visible " + expr, () => view("(()=>{const e=" + expr + "; if(!e)return; const r=e.getBoundingClientRect();return r.width&&r.height&&{x:Math.round(r.x+r.width/2),y:Math.round(r.y+r.height/2)}})()"));
    await view.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...pt });
    await view.send("Input.dispatchMouseEvent", { type: "mousePressed", ...pt, button, buttons: button === "right" ? 2 : 1, clickCount: 1 });
    await view.send("Input.dispatchMouseEvent", { type: "mouseReleased", ...pt, button, buttons: 0, clickCount: 1 });
    await delay(110);
  }
  const toolbarButton = (name) => query(toolbar + ' [aria-label="' + name + '"]');
  for (const v of [first, second]) {
    await until("visible terminal toggle", () => v(query('[data-section="top-tabs-host-tree-toggle"][data-visible=true] button') + "!==null"));
    await delay(300);
    await until("tree opened", async () => {
      if (await visible(v)) return true;
      await click(v, query('[data-section="top-tabs-host-tree-toggle"] button'));
      await delay(300);
      return visible(v);
    });
  }
  if (vaultForWidths) {
    const mainXid = await xid("Vaults");
    return require("./host-editor-width-reference.cjs")({main:vaultForWidths, first, second, click, query, until, tree, xdo, leftXid, mainXid});
  }
  await click(first, toolbarButton("Search"));
  await until("A search", () => first(query(tree + ' input[placeholder="Search hosts..."]') + "?.closest('.overflow-hidden')?.classList.contains('opacity-100')===true"));
  assert.equal(await second(query(tree + ' input[placeholder="Search hosts..."]') + "?.closest('.overflow-hidden')?.classList.contains('opacity-100')===true"), false);
  console.log("Only the left tree opened its Search toolbar.");
  await click(first, toolbarButton("Search"));
  const prev = await widths(), start = await stored(second);
  const handle = await second("(()=>{const r=" + query(tree + " > div.cursor-ew-resize") + ".getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height*.5}})()");
  await second.send("Input.dispatchMouseEvent", { type: "mousePressed", ...handle, button: "left", buttons: 1, clickCount: 1 });
  await second.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: handle.x + 72, y: handle.y, buttons: 1 });
  await until("right width expands", async () => Math.abs((await widths())[1] - prev[1] - 72) < 1);
  assert.equal((await widths())[0], prev[0]);
  assert.equal(await stored(second), start);
  await second.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: handle.x + 72, y: handle.y, button: "left", buttons: 0, clickCount: 1 });
  await until("shared committed width", async () => Math.abs((await widths())[0] - prev[0] - 72) < 1);
  console.log("Left and right widths", prev, "after right release", await widths(), "committed", await stored(second));
  const row = (id) => query(tree + ' [data-host-id="' + id + '"]');
  const menu = (view, title) => click(view, '[...document.querySelectorAll("[role=menuitem]")].find(e=>e.textContent.trim()===' + JSON.stringify(title) + ")");
  const tag = (text) => "[...document.querySelectorAll(" + JSON.stringify(tree + " button") + ")].find(e=>e.textContent.trim()===" + JSON.stringify(text) + ")";
  await click(first, toolbarButton("Filter by tags"));
  await click(first, tag("red"));
  await until("red tag in A", () => first(row("red") + "!==null && " + row("blue") + "===null"));
  assert(await second(row("blue") + "!==null"));
  await click(second, toolbarButton("Filter by tags"));
  await click(second, tag("blue"));
  await until("blue tag in B", () => second(row("red") + "===null && " + row("blue") + "!==null"));
  await click(second, tag("Clear selection"));
  await click(second, toolbarButton("Filter by tags"));
  assert(await first(row("blue") + "===null"));
  await click(first, tag("Clear selection"));
  await click(first, toolbarButton("Filter by tags"));
  const reset = "[...document.querySelectorAll('[role=menuitem]')].some(e=>e.textContent.trim()==='Reset to default')";
  await click(first, toolbarButton("Search"), "right");
  await until("customize A", () => first(reset));
  assert(!await second(reset));
  await click(second, toolbarButton("Search"), "right");
  await until("customize B", () => second(reset));
  await key(second, "Escape", "Escape", 27);
  await until("B dismissed", async () => !await second(reset));
  assert(await first(reset));
  await key(first, "Escape", "Escape", 27);
  await until("A dismissed", async () => !await first(reset));
  console.log("Independent tag filters and toolbar menus: B Escape did not dismiss A's open menu.");
  const edit = async (view, id) => {
    await click(view, row(id), "right");
    await menu(view, "Rename");
    await until("inline rename " + id, () => view(row(id) + ".querySelector('input')!==null"));
  };
  xdo("windowraise", leftXid, "windowfocus", "--sync", leftXid);
  await delay(140);
  await edit(first, "red");
  assert.equal(await second(row("red") + ".querySelector('input')!==null"), false);
  await click(first, row("red") + ".querySelector('input')");
  xdo("key", "--clearmodifiers", "ctrl+a");
  xdo("type", "--clearmodifiers", "--delay", "15", "--", "Red draft");
  await until("typed into actual X focused Red input", async () => await first(row("red") + ".querySelector('input')?.value") === "Red draft");
  assert.equal(await first(row("red") + ".querySelector('input').value"), "Red draft");
  xdo("windowraise", rightXid, "windowfocus", "--sync", rightXid);
  await delay(300);
  assert.equal(await first(row("red") + ".querySelector('input')"), null);
  await until("native focus loss committed Red draft", async () => await first("JSON.parse(localStorage.getItem('netcatty_hosts_v1')).find(h=>h.id==='red').label") === "Red draft");
  await edit(second, "blue");
  async function key(v, k, code, n) {
    for (const type of ["keyDown", "keyUp"]) await v.send("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: n });
  }
  await key(second, "Escape", "Escape", 27);
  xdo("windowraise", leftXid, "windowfocus", "--sync", leftXid);
  await edit(first, "red");
  await first("document.querySelector('[data-host-id=red] input').select();true");
  await first.send("Input.insertText", { text: "Red retained" });
  await key(first, "Enter", "Enter", 13);
  await until("independent rename on disk", async () => await first("JSON.parse(localStorage.getItem('netcatty_hosts_v1')).find(h=>h.id==='red')?.label") === "Red retained");
  assert.equal(await second("JSON.parse(localStorage.getItem('netcatty_hosts_v1')).find(h=>h.id==='blue').label"), "Blue host");
  console.log("A physical switch committed its focused Red draft; B cancelled Blue, then A alone renamed on Enter.");
  const del = async (v, id) => {
    await click(v, row(id), "right");
    await menu(v, "Delete");
    await until("host delete confirmation", () => v("!!document.querySelector('[role=dialog],[role=alertdialog]')"));
  };
  await del(first, "red");
  assert(!await second("!!document.querySelector('[role=dialog],[role=alertdialog]')"));
  await del(second, "blue");
  const action = (v, name) => click(v, "[...document.querySelector('[role=dialog],[role=alertdialog]').querySelectorAll('button')].find(e=>e.textContent.trim()===" + JSON.stringify(name) + ")");
  await action(second, "Cancel");
  assert(await first("!!document.querySelector('[role=dialog],[role=alertdialog]')"));
  await action(first, "Delete");
  await until("only A's red was deleted", async () => await first("JSON.parse(localStorage.getItem('netcatty_hosts_v1')).map(h=>h.id).sort().join(',')") === "blue,other");
  console.log("Two confirmations target independent host IDs; only Red was removed.");
  const bounds = await second("(()=>{const r=" + row("blue") + ".getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()");
  for (const clickCount of [1, 2]) {
    for (const type of ["mousePressed", "mouseReleased"]) await second.send("Input.dispatchMouseEvent", { type, ...bounds, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount });
  }
  await until("Blue active in B", () => second(row("blue") + ".dataset.active==='true'"));
  assert(await first(row("blue") + ".dataset.active==='false'"));
  console.log("Connecting Blue selected the active row in the right session window alone.");
};
