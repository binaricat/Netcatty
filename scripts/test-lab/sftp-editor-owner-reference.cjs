const assert = require("node:assert/strict");

module.exports = async ({ main, BrowserWindow, click, selectWindow, js, current, clickNode,
  control, wait, replace, key, docker }, { mode, other }) => {
  const refuse = process.env.NETCATTY_SFTP_EDITOR_OWNER_PERMISSION === "1";
  const remote = (name) => docker("cat", "/home/nctclone/" + name);
  const dialog = () => js("document.querySelector('[role=dialog]')?.innerText || ''");
  async function choose(text) {
    await clickNode("Array.from(document.querySelectorAll('[role=dialog] button')).find(b=>b.textContent.trim()===" +
      JSON.stringify(text) + ")");
  }
  const workers = () => docker("sh", "-c", "ps -C sftp-server -o pid= || true").split(/\s+/).filter(Boolean);
  const firstOwner = await js("window.testFirstSftpId=window.statusNow().active");
  await click("edit-file");
  await wait("first remote file", async () => await current() === "ORIGINAL\n");
  await replace("FIRST_IN_PROGRESS");
  await clickNode(control("button .lucide-square-arrow-out-up-right"));
  await wait("shared editor opened", () => BrowserWindow.getAllWindows().some(w=>w!==main && w!==other));
  const popup = BrowserWindow.getAllWindows().find(w=>w!==main && w!==other);
  selectWindow(main);
  await wait("first modal transfer acknowledged in source",()=>js("!document.querySelector('[role=dialog]')"));
  const firstWorkers = workers();
  assert.ok(firstWorkers.length);
  if (mode === "sftp") {
    await click("add-owner");
    await wait("second real SFTP tab", async()=>await js("window.ownerConnected && window.statusNow().active!==window.testFirstSftpId && window.statusNow().rfiles.includes('aaa-second.txt')"));
  }
  const secondOwner = await js("window.statusNow().active");
  assert.equal(secondOwner === firstOwner, mode !== "sftp");
  await click("edit-two");
  await wait("other remote file",async()=>await current()==="SECOND\n");
  await replace("SECOND_INDEPENDENT_DRAFT");
  await clickNode(control("button .lucide-square-arrow-out-up-right"));
  selectWindow(popup);
  const label = (name) => "Array.from(document.querySelectorAll('button.group span.truncate')).find(n=>n.textContent.includes("+JSON.stringify(name)+"))";
  await wait("second editor received first and second tabs", () => js("Boolean("+label("proof.txt")+") && Boolean("+label("aaa-second.txt")+")"));
  await clickNode(label("proof.txt"));
  await wait("original detached draft",async()=>await current()==="FIRST_IN_PROGRESS");
  await replace("FIRST_TO_SAVE");
  const pids=docker("ps","-C","sftp-server","-o","pid=").split(/\s+/);
  assert.ok(pids.length && pids.every(p=>/^\d+$/.test(p)));
  async function request() {
    selectWindow(main);
    if(mode==="sftp" || mode==="last-sftp") {
      await click("choose-owner");
      await wait("correct SFTP owner selected",async()=>await js("window.statusNow().active===window.testFirstSftpId"));
      await click("close-owner");
    } else main.close();
    await wait("release focused the detached editor at its close prompt", () => popup.isFocused());
    selectWindow(popup);
    await wait("first document asks during pending save",async()=>(await dialog()).includes("proof.txt"));
  }
  docker("kill","-STOP",...pids);
  try {
    key("ctrl+s");
    await wait("write is held",()=>js("window.monaco.editor.getEditors().find(e=>e.hasTextFocus())?.getOption(monaco.editor.EditorOption.readOnly)"));
    await request();
    await choose("Cancel");
    await wait("first cancellation kept both editors",async()=>!(await dialog()) && await js("Boolean("+label("aaa-second.txt")+")"));
    assert.ok(!main.isDestroyed() && !other.isDestroyed());
    await request();
    await choose("Save and close");
    assert.ok(!main.isDestroyed() && !other.isDestroyed());
    assert.equal(remote("proof.txt"),"ORIGINAL");
    assert.equal(remote("aaa-second.txt"),"SECOND");
    if (refuse) docker("chmod","0444","/home/nctclone/proof.txt");
  } finally {
    docker("kill","-CONT",...pids);
  }
  if (refuse) {
    await wait("server permission error delivered to the detached editor",
      () => js("document.body.innerText.toLowerCase().includes('permission denied')"));
    assert.ok(!main.isDestroyed() && !other.isDestroyed());
    assert.equal(remote("proof.txt"),"ORIGINAL");
    assert.equal(await current(),"FIRST_TO_SAVE");
    docker("chmod","0644","/home/nctclone/proof.txt");
    await request();
    await choose("Save and close");
  }
  await wait("one accepted write reached the server",()=>remote("proof.txt")==="FIRST_TO_SAVE");
  if(mode==="sftp") {
    await wait("only first editor closed",async()=> !await js("Boolean("+label("proof.txt")+")") && await current()==="SECOND_INDEPENDENT_DRAFT");
    await wait("only requested remote tab closed",async()=>await main.webContents.executeJavaScript("!window.statusNow().ids.includes("+JSON.stringify(firstOwner)+") && window.statusNow().ids.includes("+JSON.stringify(secondOwner)+")"));
    await wait("closed SFTP connection released its browse channel", () => firstWorkers.every(pid => !workers().includes(pid)));
    assert.equal(remote("aaa-second.txt"),"SECOND");
    await replace("SECOND_EXPLICIT_SAVE");
    key("ctrl+s");
    await wait("remaining owner's independent editor writes its own file",()=>remote("aaa-second.txt")==="SECOND_EXPLICIT_SAVE");
    assert.ok(!main.isDestroyed() && !other.isDestroyed());
    popup.destroy();main.destroy();
  } else {
    await wait("second independent dirty draft asks separately",async()=>(await dialog()).includes("aaa-second.txt"));
    assert.ok(!main.isDestroyed() && !other.isDestroyed());
    await choose("Save and close");
    if (mode === "last-sftp") {
      await wait("last SFTP connection closed its editors", () => popup.isDestroyed() && !main.isDestroyed());
      await wait("server released its final browse channel", () => workers().length === 0);
      assert.equal(await main.webContents.executeJavaScript("window.statusNow().ids.length"),0);
      main.destroy();
    } else {
      await wait("original requesting window and its editor have closed",()=>main.isDestroyed() && popup.isDestroyed());
    }
    assert.equal(remote("aaa-second.txt"),"SECOND_INDEPENDENT_DRAFT");
    assert.ok(!other.isDestroyed());
  }
  console.log(mode, "Cancel retained owner and both drafts; Save and close covered exactly its original owner, unrelated source survived; verified both real files.");
  other.destroy();
};
