// Called by workspace-add-reference.cjs after the three-target workspace was created in Electron.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

module.exports = async function checkWorkspaceCopy({ web, dir, read, click, until, byText, bridge, sessions, sourceId }) {
  const invoke = (name, ...args) => read(`window.workspaceCopy.${name}(...${JSON.stringify(args)})`);
  const snapshot = id => invoke("snapshot", id);
  const quote = value => "'" + value.replaceAll("'", "'\\''") + "'";
  const source = await snapshot(sourceId);
  const ids = source.panes.map(pane => pane.id);
  const directories = ids.map((_, index) => path.join(dir, "copy-pane " + (index + 1)));
  const terminals = new Set();

  async function launchAndReadDirectory(id, directory, changeDirectory) {
    await read("window.startReferencePty(" + JSON.stringify(id) + ")");
    const pid = sessions.get(id).proc.pid;
    const receipt = path.join(dir, id + "-copy-report");
    if (changeDirectory) fs.mkdirSync(directory);
    const cd = changeDirectory ? "cd " + quote(directory) + " && " : "";
    bridge.writeToSession({sender: web}, {sessionId: id, data: cd + "{ pwd -P; tty; } > " + quote(receipt) + "\r"});
    const deadline = Date.now() + 5000;
    let output;
    do {
      if (fs.existsSync(receipt)) output = fs.readFileSync(receipt, "utf8").trimEnd().split("\n");
      if (output?.length === 2) break;
      await new Promise(resolve => setTimeout(resolve, 30));
    } while (Date.now() < deadline);
    assert.equal(output?.[0], directory);
    assert.match(output[1], /^\/dev\/pts\/\d+$/);
    assert(!terminals.has(output[1]), "Each source and clone needs its own live PTY");
    terminals.add(output[1]);
    const liveCwd = fs.realpathSync("/proc/" + pid + "/cwd");
    assert.equal(liveCwd, output[0]);
    if (changeDirectory) await invoke("updateTrackedCwd", id, liveCwd);
  }

  for (const [index, id] of ids.entries()) await launchAndReadDirectory(id, directories[index], true);
  await invoke("configure", sourceId, ids);
  await until('window.state.workspaces.some(w => w.title === "Right neighbor")');
  const shape = node => node.type === "pane" ? "pane" : {
    direction: node.direction, sizes: node.sizes, children: node.children.map(shape),
  };
  const nodeIds = node => [node.id, ...(node.children ?? []).flatMap(nodeIds)];
  const allNodeIds = new Set(nodeIds((await snapshot(sourceId)).workspace.root));
  const createdIds = new Set(ids);
  for (const viewMode of ["focus", "split"]) {
    if (viewMode === "split") await invoke("toggleWorkspaceViewMode", sourceId);
    await until(`window.workspaceCopy.snapshot(${JSON.stringify(sourceId)}).workspace.viewMode === ${JSON.stringify(viewMode)}`);
    const before = await snapshot(sourceId), ws = before.workspace;
    assert.equal(ws.title, "Shells in three directories");
    assert.equal(ws.autoTitle, false);
    assert.equal(ws.focusedSessionId, ids[2]);
    assert.deepEqual(ws.focusSessionOrder, [ids[2], ids[0], ids[1]]);
    assert.deepEqual(ws.root.sizes, [1, 2, 3]);
    assert.equal(before.panes[1].customName, "Named pane");

    // Right-click the inactive source. Selection in the menu routes to its id.
    const tab = `document.querySelector('[data-tab-id="${sourceId}"]')`;
    await click(tab, "right");
    await click(byText('[role="menuitem"]', "Copy Tab"));
    await until(`window.state.workspaces.length === ${before.order.length + 1}`);
    const cloneId = await read("window.state.active");
    assert(!before.order.includes(cloneId));
    const clone = await snapshot(cloneId);
    const expectedOrder = [...before.order];
    expectedOrder.splice(before.order.indexOf(sourceId) + 1, 0, cloneId);
    assert.deepEqual(clone.order, expectedOrder);
    assert.deepEqual(await read('[...document.querySelectorAll("[data-tab-id]")].map(el => el.dataset.tabId)'), expectedOrder);
    assert.deepEqual((await snapshot(sourceId)).workspace, ws);
    assert.equal(clone.workspace.title, ws.title);
    assert.equal(clone.workspace.autoTitle, false);
    assert.equal(clone.workspace.generatedTitle, false);
    assert.equal(clone.workspace.viewMode, viewMode);
    assert.deepEqual(shape(clone.workspace.root), shape(ws.root));
    assert.equal(clone.workspace.focusedSessionId, clone.panes[2].id);
    assert.deepEqual(clone.workspace.focusSessionOrder, [2, 0, 1].map(i => clone.panes[i].id));
    assert.equal(clone.panes[1].hostLabel, "Named pane");
    assert.equal(clone.panes[1].customName, undefined);
    assert.deepEqual(clone.panes.map(p => p.hostId), source.panes.map(p => p.hostId));
    const newNodes = nodeIds(clone.workspace.root);
    assert.equal(newNodes.length, 4);
    for (const id of newNodes) {
      assert(!allNodeIds.has(id));
      allNodeIds.add(id);
    }
    for (const [index, pane] of clone.panes.entries()) {
      assert(!createdIds.has(pane.id));
      createdIds.add(pane.id);
      assert.equal(pane.workspaceId, cloneId);
      assert.equal(pane.localStartDir, directories[index]);
      await launchAndReadDirectory(pane.id, directories[index], false);
    }
    console.log("Copy Tab", viewMode, "kept title, pane label, focus, reordered focus list and split weights;",
      "fresh workspace, three session IDs and four node IDs; tab position", clone.order.indexOf(cloneId),
      "after source", before.order.indexOf(sourceId), "live pane directories", directories.map(p => path.basename(p)));
  }
  assert.equal(terminals.size, 9);
};
