const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");

module.exports = async ({spec, main, until, press, xdo, name, marker, chosen, find, inputPath, pathField, field, delay}) => {
  const dialog = "document.querySelector('[role=dialog][data-state=open]')";
  const editor = "(" + dialog + ")?.querySelector('input')";
  const read = selector => main("(" + selector + ")?.value ?? null");
  const copied = () => execFileSync("xclip", ["-selection", "clipboard", "-o"], {encoding: "utf8"});
  const files = () => execFileSync("docker", ["exec", spec.container, "ls", "-1", "/home/nctclone"], {encoding: "utf8"}).split("\n");
  async function copyText(selector, expected) {
    xdo("key", "ctrl+a", "ctrl+c");
    await until("text selection copied instead of opening Rename", () => copied() === expected);
    assert.equal(await main("document.activeElement === (" + selector + ")"), true);
    assert.equal(await main("!!(" + dialog + ")"), false);
    console.log(name, "input kept focus and copied", expected);
  }
  await press(chosen(marker));
  await inputPath();
  await copyText(pathField, await read(pathField));
  xdo("key", "Escape");
  await press(chosen(marker));
  xdo("key", "ctrl+f");
  await until("filter has focus", () => main("document.activeElement === (" + field + ")"));
  xdo("type", "--clearmodifiers", "--", "marker");
  await until("filter received text", async () => (await read(field)) === "marker");
  await copyText(field, "marker");
  xdo("key", "Escape");
  await delay(250);
  if (await read(field) !== null) xdo("key", "Escape");
  const renamed = name + "-marker-renamed.txt";
  async function rename(from, to, view) {
    await press(chosen(from));
    xdo("key", "ctrl+c");
    await until(view + " shortcut opened Rename for " + from, async () => await read(editor) === from);
    const dimensions = await main(`(async () => {
      const rename = ${dialog};
      await Promise.all(rename.getAnimations().map(animation => animation.finished.catch(() => {})));
      const rectangle = rename.getBoundingClientRect();
      return [rectangle.width, rectangle.height, document.activeElement === (${editor})];
    })()`);
    assert.equal(dimensions[2], true);
    console.log(name, view, "Rename dialog", dimensions.slice(0, 2));
    xdo("key", "ctrl+a");
    xdo("type", "--clearmodifiers", "--", to);
    await until("rename text changed", async () => await read(editor) === to);
    xdo("key", "Return");
    await until("renamed file on SSH server", () => {
      const entries = files();
      return entries.includes(to) && !entries.includes(from);
    });
    console.log(name, view, from, "->", to);
  }
  await rename(marker, renamed, "list");
  await press(find('[aria-label="Switch to tree view"]'));
  await rename(renamed, marker, "tree");
  await press(find('[aria-label="Switch to list view"]'));
};
