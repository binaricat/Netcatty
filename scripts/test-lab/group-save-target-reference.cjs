const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async function checkGroupTarget(view, until, pid) {
  const xdo = (...args) => require("node:child_process").execFileSync("xdotool", args.map(String), {encoding:"utf8"}).trim();
  const xid = await until("actual Vault window", () => xdo("search", "--all", "--onlyvisible", "--pid", pid, "--name", ".*").split(/\s+/)[0]);
  xdo("windowraise", xid, "windowfocus", "--sync", xid);
  const groups = ["A-only", "B-only"];
  const hosts = groups.map((group, i) => ({
    id: "host-" + i, label: group + " member", group, hostname: "localhost",
    username: "", protocol: "local", os: "linux", tags: [],
  }));
  const panel = "document.querySelector('[data-section=group-details-panel]')";
  const row = group => "document.querySelector('[data-group-path=" + group + "]')";
  const field = panel + ".querySelector('input')";
  let mode;
  async function seed() {
    await view("localStorage.setItem('netcatty_vault_hosts_view_mode_v1'," + JSON.stringify(mode) + ")");
    for (const [key, data] of [["netcatty_hosts_v1", hosts], ["netcatty_groups_v1", groups], ["netcatty_group_configs_v1", []]]) {
      await view("localStorage.setItem(" + JSON.stringify(key) + "," + JSON.stringify(JSON.stringify(data)) + ")");
    }
    await view("location.reload();true");
    await until("original group cards", () => view("!!" + row("A-only") + " && !!" + row("B-only")));
  }
  async function click(expression, mouse = "left", count = 1) {
    const pos = await until("visible " + expression, () => view("(()=>{const e=" + expression + ";if(!e)return;const r=e.getBoundingClientRect();return r.width&&r.height&&{x:r.x+r.width/2,y:r.y+r.height/2}})()"));
    await view.send("Input.dispatchMouseEvent", {type:"mouseMoved", ...pos});
    for (let i = 1; i <= count; i++) {
      await view.send("Input.dispatchMouseEvent", {type:"mousePressed", ...pos, button:mouse, buttons:mouse==="right"?2:1, clickCount:i});
      await view.send("Input.dispatchMouseEvent", {type:"mouseReleased", ...pos, button:mouse, buttons:0, clickCount:i});
    }
    await delay(140);
  }
  async function edit(group, value, pencil) {
    console.log("Opening group settings",group);
    if (pencil) {
      const attr = mode === "tree" ? "data-host-tree-group-edit-button" : "data-vault-group-edit-button";
      await click("document.querySelector('[" + attr + "=" + group + "]')");
    } else {
      await click(row(group), "right");
      await click("[...document.querySelectorAll('[role=menuitem]')].find(e=>e.textContent.trim()==='Group Settings')");
    }
    await until("editor for " + group, () => view(field + "?.value===" + JSON.stringify(group)));
    await until("editor name actually has focus", async () => {
      await click(field);
      return view("document.activeElement === " + field);
    });

    await view.send("Input.dispatchKeyEvent",{type:"rawKeyDown",key:"Home",code:"Home",windowsVirtualKeyCode:36});
    await view.send("Input.dispatchKeyEvent",{type:"keyUp",key:"Home",code:"Home",windowsVirtualKeyCode:36});
    await view.send("Input.dispatchKeyEvent",{type:"rawKeyDown",key:"End",code:"End",modifiers:8,windowsVirtualKeyCode:35});
    await view.send("Input.dispatchKeyEvent",{type:"keyUp",key:"End",code:"End",modifiers:8,windowsVirtualKeyCode:35});
    await view.send("Input.insertText",{text:value});
    await until("edited group name", () => view(field + ".value===" + JSON.stringify(value)));
  }
  async function saved(expected) {
    const save = "[..." + panel + ".querySelectorAll('button[aria-label]')].find(e=>(e.getAttribute('aria-label')||'').toLowerCase().includes('save'))";
    await click(save);

    await until("group editor closes", () => view("!" + panel));
    const keys = "JSON.parse(localStorage.getItem('netcatty_groups_v1'))";
    const members = "JSON.parse(localStorage.getItem('netcatty_hosts_v1')).sort((a,b)=>a.id.localeCompare(b.id)).map(h=>h.group)";
    await until("group names and host assignments persisted", async () =>
      JSON.stringify((await view(keys)).sort()) === JSON.stringify(expected.toSorted()) &&
      JSON.stringify(await view(members)) === JSON.stringify(expected));
    console.log(mode, "stored groups and member assignments", await view(keys), await view(members));
  }
  for (mode of ["grid", "list", "tree"]) {
    await seed();
    await edit("A-only", "A-renamed", mode === "tree");
    await click(row("B-only"), "left", mode === "tree" ? 1 : 2);
    await until("B member in browsed group", () => view("!!document.querySelector('[data-host-id=host-1]')" +
      (mode === "tree" ? "" : " && !" + row("A-only"))));
    assert.equal(await view(field + ".value"), "A-renamed");
    await saved(["A-renamed","B-only"]);

    await seed();
    await edit("A-only", "A-discarded", true);
    await edit("B-only", "B-renamed", true);
    await saved(["A-only","B-renamed"]);
  }

  mode = "tree";
  await seed();
  await edit("A-only", "A-final", true);
  await click(row("B-only"), "right");
  await click("[...document.querySelectorAll('[role=menuitem]')].find(e=>/rename/i.test(e.textContent))");
  const inline = "document.querySelector('[data-inline-group-edit=true] input, input[data-inline-group-edit=true]')";
  await until("B inline rename input", () => view(inline + "?.value==='B-only'"));
  await until("actual selected B name", async () => {
    await click(inline, "left", 3);
    return view("(()=>{const e="+inline+";return e && e===document.activeElement && e.selectionStart===0 && e.selectionEnd===e.value.length})()");
  });
  await view.send("Input.insertText",{text:"B-other"});
  await until("B name entered", () => view(inline + "?.value==='B-other'"));
  await view.send("Input.dispatchKeyEvent",{type:"rawKeyDown",key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
  await view.send("Input.dispatchKeyEvent",{type:"keyUp",key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
  await until("different group renamed on disk", () => view("JSON.parse(localStorage.getItem('netcatty_groups_v1')).includes('B-other')"));
  assert.equal(await view(field + ".value"),"A-final");
  await saved(["A-final","B-other"]);
};
