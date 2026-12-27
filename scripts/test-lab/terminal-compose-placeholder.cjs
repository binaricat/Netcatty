// Run against a built Electron reference. Read the computed style, without capturing a window.
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { pathToFileURL } = require("node:url");
const assert = require("node:assert/strict");

const upstream = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
const executable = process.env.NETCATTY_TEST_BROWSER || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const assets = path.join(upstream, "dist/assets");
const stylesheets = fs.readdirSync(assets).filter(name => /^index-[\w-]+\.css$/.test(name));
assert.equal(stylesheets.length, 1, "build the original renderer before running this check");
const css = pathToFileURL(path.join(assets, stylesheets[0])).href;
const source = fs.readFileSync(path.join(upstream, "components/terminal/TerminalComposeBar.tsx"), "utf8");
const at = source.indexOf("<textarea");
const field = source.slice(at, source.indexOf("/>", at));
const classes = [...field.matchAll(/^\s*'([^']+)'[,)]/gm)].map(match => match[1]).join(" ");
assert(classes.includes("placeholder:opacity-70"));
const work = fs.mkdtempSync(path.join(os.tmpdir(), "netcatty-compose-reference-"));
try {
  const page = path.join(work, "reference.html");
  fs.writeFileSync(page, `<link rel="stylesheet" href="${css}"><textarea placeholder="Command" class="${classes}"></textarea>
<pre id="out"></pre><script>window.onload=()=>{
const input=document.querySelector('textarea');
out.textContent=JSON.stringify(['#d4d4d4','#103050','#d0905020','#00bba7'].map(fg=>{
input.style.color=fg; const style=getComputedStyle(input,'::placeholder');return [fg,style.color,style.opacity];}));
}</script>`);
  const dom = execFileSync(executable, ["--headless", "--disable-gpu", "--disable-background-networking",
    "--no-first-run", "--user-data-dir=" + path.join(work, "profile"), "--dump-dom", pathToFileURL(page).href],
    { encoding: "utf8", timeout: 30000, stdio: ["ignore", "pipe", "ignore"] });
  const samples = JSON.parse(dom.match(/<pre id="out">(.*?)<\/pre>/s)[1]);
  for (const [fg, color, opacity] of samples) {
    const baseAlpha = fg.length === 9 ? parseInt(fg.slice(7), 16) / 255 : 1;
    const alpha = Number(color.match(/\/\s*([0-9.]+)\)/)[1]);
    assert.equal(Number(opacity), 0.7);
    assert(Math.abs(alpha * Number(opacity) - baseAlpha * 0.35) < 0.000001, fg);
  }
  console.log("Four original terminal placeholders matched, including a translucent foreground.");
} finally {
  fs.rmSync(work, { recursive: true, force: true });
}
