const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
const fs = require("node:fs");

module.exports = async ({spec, name, main, until, xdo, press, chosen, marker, delay}) => {
  if (process.env.NETCATTY_SFTP_PERMISSIONS_KEYS === "1") {
    return require("./sftp-permissions-keys-reference.cjs")({spec, name, main, until, xdo, press, chosen, marker});
  }
  const local = name === "local";
  const file = local ? process.env.NETCATTY_MODAL_PROBE_LOCAL : "/home/nctclone/" + marker;
  const payload = `keep ${name} ${marker}`;
  const docker = (...args) => execFileSync("docker", ["exec", spec.container, ...args], {encoding: "utf8"});
  const read = () => local ? fs.readFileSync(file, "utf8") : docker("cat", file);
  const exists = () => local ? fs.existsSync(file)
    : docker("sh", "-c", '[ ! -e "$1" ] || echo yes', "sh", file).trim() === "yes";
  function write() {
    if (local) fs.writeFileSync(file, payload);
    else docker("sh", "-ec", 'printf %s "$1" > "$2"; chown nctclone "$2"', "sh", payload, file);
  }

  const openDialogs = "[...document.querySelectorAll('[role=dialog][data-state=open]')]";
  const dialog = `${openDialogs}.at(-1)`;
  const menu = "document.querySelector('[role=menu][data-state=open]')";
  const focus = () => main(`(() => {
    const node = document.activeElement;
    if (node.tagName === 'INPUT') return 'input';
    return node.getAttribute('aria-label') || node.textContent.trim() || node.tagName;
  })()`);

  async function menuAction(label) {
    await press(chosen(marker), 3);
    await press(`[...(${menu}).querySelectorAll('[role=menuitem]')].find(
      node => node.textContent.trim().startsWith(${JSON.stringify(label)})
    )`);
  }

  async function measure(label) {
    const sizes = await main(`(() => {
      const dialog = ${dialog};
      const buttons = [...dialog.querySelectorAll('button')];
      const find = label => buttons.find(button => button.textContent.trim() === label);
      return [dialog, find('Cancel'), find(${JSON.stringify(label)})].map(element => {
        const {width, height} = element.getBoundingClientRect();
        return [width, height];
      });
    })()`);
    console.log(name, label, "dialog/cancel/confirm", JSON.stringify(sizes));
  }

  async function round(label) {
    const trace = [await focus()];
    for (const key of ["Tab", "Tab", "Tab", "shift+Tab", "shift+Tab", "shift+Tab"]) {
      xdo("key", key);
      await delay(85);
      trace.push(await focus());
    }
    console.log(name, label, "Tab/Shift+Tab", JSON.stringify(trace));
    return trace;
  }

  async function escape(label) {
    xdo("key", "Escape");
    await until(label + " closed", () => main(`${openDialogs}.length === 0`));
    assert.equal(read(), payload);
  }

  write();
  await menuAction("Delete");
  await until("Delete focused", async () => (await focus()) === "Delete");
  await measure("Delete");
  assert.deepEqual(await round("Delete"), ["Delete", "Close", "Cancel", "Delete", "Cancel", "Close", "Delete"]);
  await escape("Delete");

  await menuAction("Rename");
  await until("Rename input focused", async () => (await focus()) === "input");
  xdo("key", "ctrl+a");
  xdo("type", "--clearmodifiers", "--", "never-committed.txt");
  await round("Rename");
  await escape("Rename");

  await menuAction("New Folder");
  await until("New Folder input focused", async () => (await focus()) === "input");
  xdo("type", "--clearmodifiers", "--", "never-created-folder");
  await round("New Folder");
  await escape("New Folder");

  await menuAction("Delete");
  await until("Delete focused again", async () => (await focus()) === "Delete");
  xdo("key", "Return");
  await until("confirmed deletion of fixture", () => !exists());
  console.log(name, "Escape kept exact bytes; Enter removed disposable", marker);
  write();
};
