const assert = require("node:assert/strict");

module.exports = async ({ main, BrowserWindow, click, selectWindow, js, current, clickNode,
  control, wait, replace, key, docker }, origin) => {
  await click("edit-file");
  await wait("first file", async () => await current() === "ORIGINAL\n");
  await replace("FIRST_HELD_OPEN");
  await clickNode(control(".lucide-maximize-2"));
  await wait("first file on main tab", () => js("!document.querySelector('[role=dialog]')"));
  await clickNode(control("button .lucide-square-arrow-out-up-right"));
  await wait("first independent window", () => BrowserWindow.getAllWindows().some((w) => w !== main && w.isVisible()));
  const popup = BrowserWindow.getAllWindows().find((w) => w !== main);
  selectWindow(main);
  await click("edit-two");
  await wait("second file", async () => await current() === "SECOND\n");
  await replace("SECOND_PENDING_TRANSFER");
  if (origin === "tab") {
    await clickNode(control(".lucide-maximize-2"));
    await wait("second file on main tab", () => js("!document.querySelector('[role=dialog]')"));
  }
  popup.close();
  selectWindow(popup);
  await wait("first file closing confirmation", () => js("Boolean(document.querySelector('[role=dialog]'))"));
  selectWindow(main);
  if (origin === "tab") {
    await js("document.body.classList.add('test-show-tab');document.querySelectorAll('[data-tab-type=editor]').forEach(n=>{if(!n.textContent.includes('aaa-second.txt'))n.style.setProperty('display','none','important')})");
    const tab = "Array.from(document.querySelectorAll('[data-tab-type=editor]')).find(n=>n.textContent.includes('aaa-second.txt'))";
    await clickNode(tab, "right");
    await wait("actual tab context menu", () => js("Boolean(document.querySelector('[role=menuitem]'))"));
    await clickNode("document.querySelector('[role=menuitem] .lucide-square-arrow-out-up-right').closest('[role=menuitem]')");
    await wait("failed transfer restored draft", async () => await current() === "SECOND_PENDING_TRANSFER");
    await clickNode(tab, "right");
    await wait("source still owns tab", () => js("Boolean(document.querySelector('[role=menuitem] .lucide-square-arrow-out-up-right'))"));
    key("Escape");
    await wait("tab context menu closed", () => js("!document.querySelector('[role=menu]')"));
  } else {
    await clickNode(control("button .lucide-square-arrow-out-up-right"));
    await wait("refused transfer kept original modal", () => js("Boolean(document.querySelector('[role=dialog] .monaco-editor'))"));
  }
  await replace("SECOND_AFTER_REFUSAL");
  key("ctrl+s");
  await wait("second draft saved from main window", () => docker("cat", "/home/nctclone/aaa-second.txt") === "SECOND_AFTER_REFUSAL");
  assert.equal(docker("cat", "/home/nctclone/proof.txt"), "ORIGINAL");
  selectWindow(popup);
  await clickNode("Array.from(document.querySelectorAll('[role=dialog] button')).find(b=>b.textContent.trim()==='Cancel')");
  await replace("FIRST_AFTER_CANCEL");
  key("ctrl+s");
  await wait("first window saved its own draft", () => docker("cat", "/home/nctclone/proof.txt") === "FIRST_AFTER_CANCEL");
  assert.equal(docker("cat", "/home/nctclone/aaa-second.txt"), "SECOND_AFTER_REFUSAL");
  console.log(origin, "closing receiver retained first confirmation and second draft in source; both files saved independently");
  popup.destroy();
  main.destroy();
};
