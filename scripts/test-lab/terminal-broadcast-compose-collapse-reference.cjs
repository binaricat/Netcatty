const assert = require("node:assert/strict");
const {setTimeout: delay} = require("node:timers/promises");

module.exports = async ({main, until, ids, click, tab, inPane, buttonText, paste, toggle, received, identity}) => {
  const initial = Object.fromEntries(ids.map(id=>[id, identity(id)]));
  const ui = selector => `[...document.querySelectorAll(${JSON.stringify(selector)})].find(e => {
    const r=e.getBoundingClientRect(); return r.width>0 && r.height>0 && r.left>=0 && r.left<innerWidth && r.top>=0 && r.top<innerHeight;
  })`;
  const compose = ui('textarea[placeholder="Type command here, press Enter to send..."]');
  const target = ui('button[data-compose-send-target]');
  const toolbar = on => inPane("origin", `button[aria-label="${on ? "Disable" : "Enable"} Broadcast Mode"]`);
  async function tabClick(id, button) {
    await main(`${tab(id)}?.scrollIntoView({inline:"nearest",block:"nearest"})`);
    await click(tab(id), button);
  }
  async function expectState(broadcast, sendToAll) {
    const t = sendToAll === null ? null : sendToAll ? "all" : "active";
    await until("compose target " + t, () => main(`((${target})?.dataset.composeSendTarget ?? null) === ${JSON.stringify(t)}`));
    if (broadcast === null) {
      assert.equal(await main(`Boolean(${toolbar(true)})`), false);
    } else {
      await until("broadcast " + broadcast, () => main(`Boolean(${toolbar(broadcast)})`));
    }
  }
  async function receipt(marker, expected, route) {
    const before = Object.fromEntries(ids.map(id=>[id,received(id).length]));
    if (route === "compose") {
      await until("mouse focuses the real Compose input", async () => {
        await click(compose);
        await delay(80);
        return main(`document.activeElement === (${compose})`);
      });
      for (const type of ["keyDown", "keyUp"]) {
        await main.send("Input.dispatchKeyEvent", {type,key:"a",code:"KeyA",windowsVirtualKeyCode:65,modifiers:2});
      }
      await main.send("Input.insertText",{text:marker});
      await until("real Compose input contains marker",()=>main(`(${compose}).value === ${JSON.stringify(marker)}`));
      for (const type of ["keyDown","keyUp"]) {
        await main.send("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      }
    } else {
      await paste("origin", marker, "context");
    }
    await until("marker at intended live PTYs",()=>expected.every(id=>received(id).slice(before[id]).includes(marker)));
    await delay(200);
    for (const id of ids) {
      assert.equal(received(id).slice(before[id]).split(marker).length-1, Number(expected.includes(id)), id+" "+marker);
    }
    console.log(route, marker, expected.join(","));
  }
  async function showCompose() {
    if (!await main(`Boolean(${compose})`)) await click(inPane("origin",'button[aria-label="Compose Bar"]'));
    await until("visible Compose input",()=>main(`Boolean(${compose})`));
  }
  async function detach(ws, session) {
    await tabClick(ws, "right");
    await click(buttonText('[role="menuitem"]',"Detach "+session));
    await until("detached "+session,()=>main(`Boolean(${tab(session)})`));
    await tabClick("origin");
  }

  await tabClick("origin");
  await showCompose();
  await expectState(false, false);
  let peer;
  if (process.env.NETCATTY_BROADCAST_COMPOSE_ONLY === "1") {
    await click(target);
    await expectState(false, true);
    await receipt("composeOnlyBeforeConvert", ["origin","orphan"], "compose");
    await receipt("composeOnlyPasteBeforeConvert", ["origin"], "paste");
    await tabClick("orphan","right");
    const prior = await main("[...document.querySelectorAll('[data-tab-id]')].map(n=>n.dataset.tabId)");
    await click(buttonText('[role="menuitem"]',"Convert to Workspace"));
    const ws = await until("converted single-pane workspace", async()=>{
      const ids = await main("[...document.querySelectorAll('[data-tab-id]')].map(n=>n.dataset.tabId)");
      return !ids.includes("orphan") && ids.find(id=>!prior.includes(id));
    });
    await tabClick("origin");
    await showCompose();
    await expectState(null, null);
    await detach(ws,"orphan");
    await showCompose();
    await expectState(false, false);
    await receipt("composeOnlyWasReset", ["origin"], "compose");
    peer = "orphan";
  } else {
    await toggle("origin", false);
    await expectState(true, true);
    await receipt("beforeCollapseCompose", ["origin","orphan"], "compose");
    await receipt("beforeCollapsePaste", ["origin","orphan"], "paste");

    await tabClick("orphan");
    await click(`${tab("orphan")}.querySelector('[aria-label="Close session"]')`);
    await until("ordinary tab closed",()=>main(`!${tab("orphan")}`));
    await tabClick("origin");
    await showCompose();
    await expectState(null, null);
    await receipt("singleOrdinaryCompose", ["origin"], "compose");
    await receipt("singleOrdinaryPaste", ["origin"], "paste");

    await detach("groupB","fourth");
    await showCompose();
    await expectState(false, false);
    await receipt("newPeerComposeDisarmed", ["origin"], "compose");
    await receipt("newPeerPasteDisarmed", ["origin"], "paste");
    await click(target);
    await expectState(false, true);
    await receipt("manualComposeRearm", ["origin","fourth"], "compose");
    await receipt("composeDoesNotArmPaste", ["origin"], "paste");
    peer = "fourth";
  }
  await toggle("origin", false);
  await expectState(true, true);
  await receipt("manualToolbarRearmPaste", ["origin",peer], "paste");
  await receipt("manualToolbarRearmCompose", ["origin",peer], "compose");
  for(const id of ids) assert.equal(identity(id), initial[id], id+" launched a different process");
};
