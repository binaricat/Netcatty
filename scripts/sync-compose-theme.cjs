// Extract the terminal command bar's sRGB mix weights from the official React implementation.
const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");
const root = path.resolve(__dirname, "..");
const official = process.env.NETCATTY_ELECTRON_ROOT || path.resolve(root, "../netcatty");
const ts = createRequire(path.join(official, "package.json"))("typescript");
const sourcePath = path.join(official, "components/terminal/TerminalComposeBar.tsx");
const source = ts.createSourceFile(sourcePath, fs.readFileSync(sourcePath, "utf8"),
  ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const fn = source.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === "buildTheme");
const result = fn?.body?.statements.find(ts.isReturnStatement)?.expression;
if (!result || !ts.isObjectLiteralExpression(result)) throw Error("Review buildTheme: return object changed");

const keys = ["borderColor", "mutedFg", "hoverBg", "chipBg", "chipHoverBg"];
const weights = {};
for (const key of keys) {
  const value = result.properties.find(prop => prop.name?.getText(source) === key)?.initializer;
  if (!value || !ts.isTemplateExpression(value)) throw Error("Missing color mix for " + key);
  const [fg, bg] = value.templateSpans;
  const percent = /^ (\d+(?:\.\d+)?)%, $/.exec(fg?.literal.text);
  const complement = /^ (\d+(?:\.\d+)?)%\)$/.exec(bg?.literal.text);
  if (value.head.text !== "color-mix(in srgb, " || value.templateSpans.length !== 2 ||
      fg.expression.getText(source) !== "resolvedFg" || bg.expression.getText(source) !== "resolvedBg" ||
      !percent || !complement || Number(percent[1]) + Number(complement[1]) !== 100) {
    throw Error("Review the new upstream mix for " + key);
  }
  weights[key] = Number(percent[1]) / 100;
}
const target = path.join(root, "shared/terminal-compose-theme.json");
const expected = JSON.stringify(weights, null, 2) + "\n";
if (process.argv.includes("--check")) {
  if (fs.readFileSync(target, "utf8") !== expected) throw Error("Command bar colors have drifted. Run scripts/sync-compose-theme.cjs");
} else {
  fs.writeFileSync(target, expected);
}
