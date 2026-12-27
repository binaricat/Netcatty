const assert = require("node:assert/strict");

// Booted by the screen export lab with a genuine local PTY and production Terminal.
module.exports = async ({web, read, until, sessions}) => {
  await until("connected Bash", () => [...sessions.values()].some(session => session.pty));
  await until("painted xterm", () => read('window.activeXTerm?.cols > 20 && document.querySelector(".xterm-screen")'));

  async function mouse(type, options) {
    await web.debugger.sendCommand("Input.dispatchMouseEvent", {type, ...options});
  }

  async function press(point, button = "right") {
    for (const type of ["mousePressed", "mouseReleased"]) {
      await mouse(type, {...point, button, clickCount: 1});
    }
  }

  async function escape() {
    for (const type of ["keyDown","keyUp"]) {
      await web.debugger.sendCommand("Input.dispatchKeyEvent", {type, key:"Escape", code:"Escape", windowsVirtualKeyCode:27});
    }
  }

  async function close() {
    await escape();
    await until("context menu dismissed", () => read('!document.querySelector(\'[role="menu"][data-state="open"]\')'));
  }

  async function click(selector, {edge = false, button = "right"} = {}) {
    const point = await until("hit target " + selector, () => read(`(() => {
      const element = document.querySelector(${JSON.stringify(selector)});
      if (!element) return;
      const b = element.getBoundingClientRect();
      for (const dx of [12,28,60,100]) for (const dy of [14,32,60]) {
        const x = Math.floor(${edge} ? Math.min(innerWidth-12,b.right-dx) : b.left+Math.min(dx,b.width/2));
        const y = Math.floor(${edge} ? Math.min(innerHeight-16,b.bottom-dy) : b.top+Math.min(dy,b.height/2));
        const hit = document.elementFromPoint(x,y);
        if (element.contains(hit) || element.matches(".xterm-screen") && hit?.closest(".xterm") === element.closest(".xterm"))
          return {x,y};
      }
    })()`));
    await press(point, button);
    return point;
  }

  async function measure(label, selector = '[role="menu"]') {
    // Wait for the Radix zoom/placement animation before reading actual DOM dimensions.
    const result = await until(label, () => read(`(() => {
      const menu = [...document.querySelectorAll(${JSON.stringify(selector)})].filter(node => node.dataset.state !== "closed").at(-1);
      if (!menu || menu.getAnimations().some(animation => animation.playState === "running")) return;
      const box = node => {
        const {x,y,width,height} = node.getBoundingClientRect();
        return [x,y,width,height].map(value => Math.round(value*100)/100);
      };
      return {
        viewport:[innerWidth, innerHeight], menu:box(menu), side:menu.dataset.side,
        rows:[...menu.querySelectorAll(':scope > [role^="menuitem"],:scope > button')].map(node => ({
          text:node.textContent, box:box(node), size:getComputedStyle(node).fontSize, disabled:node.dataset.disabled !== undefined,
        })),
      };
    })()`));
    console.log(label,JSON.stringify(result));
    return result;
  }

  const widths = {};
  for (const [scheme,pane] of [["disabled",false], ["pc",false], ["mac",false], ["pc-custom",false], ["pc",true]]) {
    await read("window.menuVariant(" + JSON.stringify({scheme,pane}) + ")");
    // Wait for React to commit the requested props before dispatching the next gesture.
    await until("variant " + scheme, () => read(`document.querySelector("section[data-menu-scheme]")?.dataset.menuScheme === ${JSON.stringify(scheme+":"+pane)}`));
    await click(".xterm-screen");
    const canvas = await measure("canvas " + scheme + " workspace=" + pane);
    const save = canvas.rows.find(row => row.text.includes("Save current screen"));
    assert.equal(save.box[3], 32);
    assert.equal(save.size, "14px");
    assert(canvas.rows.find(row => row.text.startsWith("Copy")).disabled);
    if (!pane) widths[scheme] = canvas.menu[2];
    await close();
    if (scheme === "pc" && !pane) {
      assert(await read("(() => { const t=window.activeXTerm; t.select(0,t.buffer.active.baseY,4); return t.getSelection(); })()"));
      await click(".xterm-screen");
      const selected = await measure("canvas selected");
      assert.equal(selected.menu[2], canvas.menu[2]);
      assert.equal(selected.rows.find(row => row.text.startsWith("Copy")).disabled, false);
      await close();
      await read("window.activeXTerm.clearSelection()");
    }
    if (pane) {
      const anchor = await click(".xterm-screen", {edge:true});
      const edge = await measure("workspace edge");
      const [x,y,w,h] = edge.menu;
      assert.equal(edge.side, "left");
      assert(x+w <= anchor.x && y >= 36 && y+h <= edge.viewport[1]-12);
      await close();
    }
  }
  assert(widths.disabled < widths.mac && widths.mac < widths.pc && widths.pc < widths["pc-custom"], widths);

  const blank = await read(`(() => {
    const bar = document.querySelector(".terminal-topbar"), r = bar.getBoundingClientRect();
    for (let x=r.left+60; x<r.right-20; x+=8) {
      const y=Math.floor(r.top+r.height/2), hit=document.elementFromPoint(x,y);
      if (hit && bar.contains(hit) && !hit.closest("[data-toolbar-customize-root],button,[role=button]"))
        return {x:Math.floor(x),y};
    }
  })()`);
  assert(blank);
  await press(blank);
  assert((await measure("ordinary host header")).rows.some(row => row.text.includes("Save current screen")));
  await close();

  await click("[data-toolbar-customize-root]");
  const toolbar = await measure("toolbar customization");
  assert(toolbar.menu[2]>=192 && toolbar.rows.every(row => row.box[3]===32));
  const position = await read(`(() => {
    const b = document.querySelector('[role="menuitem"][aria-haspopup="menu"]').getBoundingClientRect();
    return {x:b.x+8,y:b.y+b.height/2};
  })()`);
  await mouse("mouseMoved", position);
  await until("hover opens submenu", () => read('document.querySelectorAll(\'[role="menu"][data-state="open"]\').length===2'));
  assert((await measure("toolbar submenu")).menu[2] >= 160);
  await escape();
  await close();

  await click('[data-toolbar-overflow-trigger="true"]', {button:"left"});
  const more = await measure("left-click More", '[data-section="terminal-toolbar-menu"]');
  assert.equal(more.menu[2],192);
  assert(more.rows.length && more.rows.every(row => row.box[3]===28 && row.size==="12px"));
};
