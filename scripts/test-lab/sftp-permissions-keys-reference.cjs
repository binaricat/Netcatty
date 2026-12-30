const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");

module.exports = async ({ spec, name, main, until, xdo, press, chosen, marker }) => {
  if (name === "local") return;
  const file = "/home/nctclone/" + marker;
  const remote = (...args) => execFileSync("docker", ["exec", spec.container, ...args], { encoding: "utf8" }).trim();
  const mode = () => remote("stat", "-c", "%a", file);
  const original = mode();
  const dialog = "document.querySelector('[role=dialog][data-state=open]')";
  const menuItem = "[...document.querySelectorAll('[role=menuitem]')].find(n=>n.innerText.trim().startsWith('Permissions'))";
  const cycle = Array.from({length: 9}, (_, index) => index).concat(["Cancel", "Apply", "Close"]);
  const focus = () => main(`(() => {
    const dialog = ${dialog};
    const current = document.activeElement;
    if (!dialog || !dialog.contains(current)) return null;
    if (current.type === "checkbox") return [...dialog.querySelectorAll('input[type=checkbox]')].indexOf(current);
    return current.getAttribute("aria-label") || current.textContent.trim();
  })()`);
  async function open() {
    await press(chosen(marker), 3);
    await press(menuItem);
    await until("owner Read is focused", async () => await focus() === 0);
  }
  async function keyTo(key, expected) {
    xdo("key", key);
    await until(key + " focused " + expected, async () => await focus() === expected);
  }
  async function stage() {
    xdo("key", "space");
    await until("owner Read unchecked in the draft", () => main(`(()=>{const d=${dialog};return !d.querySelector("input").checked && d.innerText.includes("244")})()`));
    assert.equal(mode(), "644");
    console.log(name, "staged 244; stored mode 644; focus", await focus());
  }
  try {
    remote("chmod", "644", file);
    await open();
    const rects = await main(`(() => {
      const surface = ${dialog};
      return [surface, surface.querySelector('input[type=checkbox]')].map(element => {
        const {width, height} = element.getBoundingClientRect();
        return [width, height];
      });
    })()`);
    console.log(name, "permissions dialog and owner Read", rects);
    for (const step of [1, -1]) {
      for (let i=1; i<=cycle.length; i++) {
        const expected = cycle[(step*i + cycle.length) % cycle.length];
        await keyTo(step === 1 ? "Tab" : "shift+Tab", expected);
      }
    }
    await stage();
    xdo("key", "Escape");
    await until("Escape dismissed permissions", () => main("!(" + dialog + ")"));
    assert.equal(mode(), "644");
    await open();
    await stage();
    for (let i=0; i<cycle.length && await focus() !== "Apply"; i++) xdo("key", "Tab");
    await until("Apply focused", async () => await focus() === "Apply");
    xdo("key", "Return");
    await until("Apply wrote staged mode to SSH server", () => mode() === "244");
    await until("applied permissions closed", () => main("!(" + dialog + ")"));
    console.log(name, "Escape kept 644; Enter on Apply wrote 244");
  } finally {
    remote("chmod", original, file);
  }
};
