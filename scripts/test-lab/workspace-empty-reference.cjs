// Exercise the production empty-workspace section and the tab actions mounted by the fixture.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

module.exports = async function checkEmptyWorkspace({ read, click, until, byText, input, row, bridge, sessions, web, dir }) {
  const snapshot = await read("window.state");
  const source = snapshot.workspaces.find(ws => ws.id === snapshot.active);
  const ids = source.panes.map(p => p.id);
  assert.equal(ids.length, 3);
  for (const sessionId of ids) bridge.closeSession({ sender: web }, { sessionId });
  await read(`window.closeAllWorkspacePanes(${JSON.stringify(ids)})`);
  const empty = 'document.querySelector("[data-section=empty-workspace]")';
  await until(`Boolean(${empty})`);
  const readSource = () => read(`window.workspaceCopy.snapshot(${JSON.stringify(source.id)})`);
  const cleared = await readSource();
  assert.equal(cleared.workspace.id, source.id);
  assert.equal(cleared.workspace.title, source.title);
  assert.equal(cleared.workspace.viewMode, source.viewMode);
  assert.equal(cleared.panes.length, 0);
  assert.equal(cleared.order.length, snapshot.workspaces.length);

  const geometry = await read(`(async () => {
    const el = ${empty}, wrap = el.firstElementChild, [icon, title, hint, button] = wrap.children;
    const faces = await document.fonts.load('400 14px "Mona Sans"', hint.textContent);
    await document.fonts.ready;
    const range = document.createRange();
    range.selectNodeContents(hint);
    const rect = n => { const b = n.getBoundingClientRect(); return [b.x, b.y, b.width, b.height]; };
    return { loadedFaces: faces.length, hintLines: range.getClientRects().length,
      maxWidth: getComputedStyle(wrap).maxWidth, scale: devicePixelRatio,
      viewport: rect(el), content: rect(wrap), icon: rect(icon), titleBox: rect(title),
      hintBox: rect(hint), buttonBox: rect(button), title: title.textContent, hint: hint.textContent,
      button: button.textContent, gap: getComputedStyle(wrap).gap, buttonMargin: getComputedStyle(button).marginTop,
      titleFont: [getComputedStyle(title).fontSize, getComputedStyle(title).fontWeight] };
  })()`);
  assert(geometry.loadedFaces > 0, "Missing bundled Mona Sans");
  assert.equal(geometry.maxWidth, "384px");
  assert.equal(geometry.hintLines, 1);
  assert.equal(geometry.title, "No terminals in this workspace");
  assert.equal(geometry.hint, "Add a local terminal or connect to a host to get started.");
  assert.equal(geometry.button, "Add Terminal");
  assert.deepEqual(geometry.icon.slice(2), [32, 32]);
  assert.deepEqual(geometry.titleFont, ["14px", "500"]);
  assert.equal(geometry.titleBox[3], 20);
  assert.equal(geometry.hintBox[3], 20);
  assert.equal(geometry.buttonBox[3], 40);
  assert.equal(geometry.hintBox[1] - geometry.titleBox[1] - geometry.titleBox[3], 12);
  assert.equal(geometry.buttonBox[1] - geometry.hintBox[1] - geometry.hintBox[3], 16);
  assert.equal(geometry.gap, "12px");
  assert.equal(geometry.buttonMargin, "4px");
  for (const dimension of [0, 1]) {
    const mid = rect => rect[dimension] + rect[dimension + 2] / 2;
    assert(Math.abs(mid(geometry.viewport) - mid(geometry.content)) <= 1);
  }

  const tab = `document.querySelector('[data-tab-id="${source.id}"]')`;
  await click(tab, "right");
  await click(byText('[role="menuitem"]', "Copy Tab"));
  await read("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
  assert.deepEqual(await readSource(), cleared);

  const addButton = byText("button", "Add Terminal");
  await click(addButton);
  await until(`Boolean(${input})`);
  await click(byText("button", "Cancel"));
  await until(`Boolean(${empty}) && !(${input})`);
  assert.deepEqual(await readSource(), cleared);

  await click(addButton);
  await click(row("Local Terminal"));
  await click(byText("button", "Add 1"));
  await until(`!(${empty}) && !(${input})`);
  const filled = await readSource();
  assert.equal(filled.workspace.id, source.id);
  assert.equal(filled.workspace.title, source.title);
  assert.equal(filled.workspace.root.type, "pane");
  assert.equal(filled.panes.length, 1);
  const id = filled.panes[0].id;
  await read(`window.startReferencePty(${JSON.stringify(id)})`);

  async function readTty(filename) {
    const marker = path.join(dir, filename);
    const quote = value => "'" + value.replaceAll("'", "'\\''") + "'";
    bridge.writeToSession({ sender: web }, { sessionId: id, data: "tty > " + quote(marker) + "\r" });
    const end = Date.now() + 5000;
    while (!(fs.existsSync(marker) && fs.statSync(marker).size) && Date.now() < end) {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    const tty = fs.readFileSync(marker, "utf8").trim();
    assert.match(tty, /^\/dev\/pts\/\d+$/);
    return tty;
  }

  const originalTty = await readTty("refilled-tty");
  const originalPid = sessions.get(id).proc.pid;
  assert.equal(fs.realpathSync("/proc/" + originalPid + "/cwd"), dir);
  console.log("Empty workspace kept its id, title and view. Copy and Cancel preserved it; Add Terminal replaced the empty root with one live pane.", geometry);

  await click(tab, "right");
  await click(byText('[role="menuitem"]', "Detach Local Terminal"));
  await until(`window.state.active === ${JSON.stringify(id)}`);
  const detached = await readSource();
  assert.equal(detached.workspace.id, source.id);
  assert.equal(detached.workspace.title, source.title);
  assert.equal(detached.workspace.viewMode, source.viewMode);
  assert.equal(detached.panes.length, 0);
  assert(detached.order.includes(id) && detached.order.includes(source.id));
  assert.equal(sessions.get(id).proc.pid, originalPid);
  assert.equal(await readTty("detached-tty"), originalTty);
  console.log("Detaching the last pane kept the empty workspace and activated the standalone session with its original tty.");
};
