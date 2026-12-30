// Measure the original React theme function with Electron's own CSS engine.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createRequire } = require("node:module");
const { execFileSync } = require("node:child_process");

const repo = path.resolve(__dirname, "../..");
const original = process.env.NETCATTY_ELECTRON_ROOT || path.resolve(repo, "../netcatty");
const fromOriginal = createRequire(path.join(original, "package.json"));
const ts = fromOriginal("typescript");
const file = path.join(original, "components/terminal/TerminalComposeBar.tsx");
const source = ts.createSourceFile(file, fs.readFileSync(file, "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const theme = source.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "buildTheme");
if (!theme) throw Error("Missing upstream buildTheme");
const themeJs = ts.transpile(theme.getText(source), { target: ts.ScriptTarget.ES2022 });

function measure() {
  const element = document.body.appendChild(document.createElement("span"));
  const keys = ["borderColor", "mutedFg", "hoverBg", "chipBg", "chipHoverBg"];
  const pairs = [
    ["dark", "#c9d1d9", "#0d1117"],
    ["light", "#24292f", "#f6f8fa"],
    ["short hex", "#ace", "#123"],
    ["two translucent colors", "#f008", "#00ff0055"],
    ["transparent foreground", "#fedcba00", "#12345678"],
    ["transparent background", "#fff", "#1230"],
    ["fully transparent", "#fedcba00", "#12345600"],
  ];
  return pairs.map(([name, foreground, background]) => {
    const tokens = buildTheme({ foreground, background });
    const expected = {};
    for (const key of keys) {
      element.style.removeProperty("color");
      element.style.color = tokens[key];
      const css = getComputedStyle(element).color;
      const match = /^color\(srgb ([\d.]+) ([\d.]+) ([\d.]+)(?: \/ ([\d.]+))?\)$/.exec(css);
      if (!match) throw Error("Unexpected computed color for " + key + ": " + css);
      const channels = match.slice(1, 4).concat(match[4] || "1").map(s => Math.round(Number(s) * 255));
      if (channels[3] === 255) channels.pop();
      expected[key] = "#" + channels.map(n => n.toString(16).padStart(2, "0")).join("");
    }
    return { name, foreground, background, expected };
  });
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-compose-palette-"));
try {
  const expression = themeJs + "\n(" + measure.toString() + ")()";
  fs.writeFileSync(path.join(tmp, "main.cjs"), `
    const {app, BrowserWindow} = require("electron");
    app.setPath("userData", __dirname + "/profile");
    app.whenReady().then(async () => {
      const w = new BrowserWindow({show:false});
      await w.loadURL("about:blank");
      const result = await w.webContents.executeJavaScript(${JSON.stringify(expression)});
      require("node:fs").writeFileSync(__dirname + "/result.json", JSON.stringify(result));
      app.quit();
    }).catch(err => {console.error(err); app.exit(1)});
  `);
  execFileSync(fromOriginal("electron"), [path.join(tmp, "main.cjs")], {stdio:"inherit", timeout:30000});
  const samples = JSON.parse(fs.readFileSync(path.join(tmp, "result.json"), "utf8"));
  const data = JSON.stringify(samples, null, 2) + "\n";
  const dest = path.join(repo, "shared/testdata/terminal-compose-colors.json");
  if (process.argv.includes("--check")) {
    require("node:assert/strict").equal(data, fs.readFileSync(dest, "utf8"));
  } else {
    fs.mkdirSync(path.dirname(dest), {recursive:true});
    fs.writeFileSync(dest, data);
  }
  console.log(samples.length + " original Electron palettes measured, five computed colors each");
} finally {
  fs.rmSync(tmp, { recursive:true, force:true });
}
