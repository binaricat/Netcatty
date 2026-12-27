// Linux/X11. Run workspace-add-reference.cjs <Electron checkout> --focus-drag on a private X display.
const assert = require("node:assert/strict");
const {execFile} = require("node:child_process");
const {promisify} = require("node:util");

const xdotool = promisify(execFile);
const selector = "[data-workspace-focus-session-id]";

module.exports = async function checkFocusReorder({read, until, win, sourceId}) {
  const rows = '[...document.querySelectorAll(' + JSON.stringify(selector) + ')]';
  const order = rows + '.map(row => row.dataset.workspaceFocusSessionId)';
  const snapshot = () => read('window.workspaceCopy.snapshot(' + JSON.stringify(sourceId) + ')');
  const windowId = String(win.getNativeWindowHandle().readUInt32LE(0));
  const outer = win.getBounds(), content = win.getContentBounds();

  async function point(id, fraction) {
    const row = rows + '.find(el => el.dataset.workspaceFocusSessionId === ' + JSON.stringify(id) + ')';
    const rect = await read('(' + row + ').getBoundingClientRect().toJSON()');
    return [Math.round(content.x - outer.x + rect.x + rect.width / 2),
      Math.round(content.y - outer.y + rect.y + rect.height * fraction)];
  }

  async function drag(source, target, fraction) {
    const start = await point(source, 0.5), end = await point(target, fraction);
    const args = ["mousemove", "--window", windowId, ...start.map(String), "mousedown", "1", "sleep", "0.12"];
    for (let step = 1; step <= 14; step++) {
      const location = start.map((value, dimension) => String(Math.round(value + (end[dimension] - value) * step / 14)));
      args.push("mousemove", "--window", windowId, ...location, "sleep", "0.035");
    }
    // Give Chromium's Xdnd target time to acknowledge the move before releasing it.
    args.push("sleep", "0.5", "mousemove", "--window", windowId, String(end[0]+1), String(end[1]),
      "sleep", "0.35", "mouseup", "1");
    await xdotool("xdotool", args);
  }

  async function checkFocusWidth() {
    const sidebar = 'document.querySelector("[data-section=terminal-workspace-sidebar]")';
    const width = sidebar + "?.getBoundingClientRect().width";
    const stored = 'localStorage.getItem("netcatty_workspace_focus_sidebar_width")';
    assert.equal(await read(width), 224);
    assert.equal(await read(stored), null);
    async function resize(delta, expected) {
      const old = await read(stored);
      const handle = await read(sidebar + '.querySelector(".cursor-ew-resize").getBoundingClientRect().toJSON()');
      assert.equal(handle.width, 8);
      const x = Math.round(content.x - outer.x + handle.x + handle.width / 2);
      const y = Math.round(content.y - outer.y + handle.y + 40);
      await xdotool("xdotool", ["mousemove", "--window", windowId, String(x), String(y), "mousedown", "1",
        "mousemove", "--window", windowId, String(x + delta), String(y)]);
      try {
        await until(width + " === " + expected);
        assert.equal(await read(stored), old);
      } finally {
        await xdotool("xdotool", ["mouseup", "1"]);
      }
      await until(stored + " === " + JSON.stringify(String(expected)));
    }
    await resize(-100, 160);
    await resize(400, 480);
    await resize(-192, 288);
    const other = await read("window.state.workspaces.find(ws => ws.id !== " + JSON.stringify(sourceId) + ").id");
    await read("window.showReferenceFocusSidebar(null)");
    await until("!(" + sidebar + ")");
    await read("window.showReferenceFocusSidebar(" + JSON.stringify(other) + ")");
    await until(width + " === 288");
    await read("window.showReferenceFocusSidebar(" + JSON.stringify(sourceId) + ")");
    await until(rows + ".length === 3");
    await resize(-64, 224);
    console.log("Electron sidebar resized to 160, 480 and 288 px; only mouseup saved, remount reused 288 px.");
  }

  // Release the debugger used by earlier menu checks while Chromium owns the native drag session.
  win.webContents.debugger.detach();
  try {
    await read('window.showReferenceFocusSidebar(' + JSON.stringify(sourceId) + ')');
    await until(rows + '.length === 3');
    await checkFocusWidth();
    const [first, second, third] = await read(order);
    const original = (await snapshot()).workspace;
    await read(`window.referenceFocusDrops=[];
      document.addEventListener("drop", e => {
        const id = e.target.closest(${JSON.stringify(selector)})?.dataset.workspaceFocusSessionId;
        if (id && e.isTrusted) window.referenceFocusDrops.push(id);
      }, true);`);
    for (const [target, fraction, expected] of [[first, 0.25, [third,first,second]], [second, 0.75, [first,second,third]]]) {
      await drag(third, target, fraction);
      await until('JSON.stringify(' + order + ') === ' + JSON.stringify(JSON.stringify(expected)));
      const workspace = (await snapshot()).workspace;
      assert.equal(workspace.focusedSessionId, original.focusedSessionId);
      assert.deepEqual(workspace.root, original.root);
      assert.deepEqual(workspace.focusSessionOrder, expected);
    }
    assert.deepEqual(await read("window.referenceFocusDrops"), [first,second]);
    console.log("Physical focus-row drops before and after changed the sidebar list, retained the focused session, and preserved the split tree.");
  } finally {
    await read("window.showReferenceFocusSidebar(null)");
    win.webContents.debugger.attach("1.3");
  }
};
