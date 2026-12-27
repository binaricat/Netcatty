// Keep each written JSX attribute and spread as a separate source citation.
const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");
const { execFileSync } = require("node:child_process");
const { sourceReferences } = require("./source-ledger-references.cjs");

const root = path.resolve(__dirname, "..");
const reference = path.resolve(process.argv[2] || path.join(root, "../netcatty"));
const ts = createRequire(path.join(reference, "package.json"))("typescript");
const git = (args, options = {}) => execFileSync("git", ["-C", reference, ...args], {
  maxBuffer: 128 * 1024 * 1024, ...options,
});
const revision = git(["rev-parse", "HEAD"], { encoding: "utf8" }).trim();
const entries = git(["ls-tree", "-rz", revision], { encoding: "utf8" }).split("\0").filter(Boolean);
const files = [];
for (const entry of entries) {
  const [, id, file] = /^\d+ blob ([\da-f]+)\t(.+)$/s.exec(entry) || [];
  if (file && /\.[jt]sx$/.test(file)) files.push({ id, file });
}
const blobs = git(["cat-file", "--batch"], { input: files.map(f => f.id).join("\n") + "\n" });
const refs = sourceReferences(path.join(root, "research/gap-ledger"));
const output = fs.openSync(path.join(root, "research/JSX-BINDINGS.tsv"), "w");
const flatten = s => s.replace(/\s+/g, " ").trim();
const write = cells => fs.writeSync(output, cells.map(String).map(flatten).join("\t") + "\n");
write(["原版文件", "起始行", "结束行", "所属函数或变量", "元素", "属性", "类型", "原版表达式", "起始行直接引用的分册条目"]);
let offset = 0;
const counts = new Map();
for (const { id, file } of files) {
  const eol = blobs.indexOf(10, offset);
  const [hash, kind, length] = blobs.toString("ascii", offset, eol).split(" ");
  if (hash !== id || kind !== "blob") throw new Error("Unexpected Git object for " + file);
  const start = eol + 1;
  offset = start + Number(length) + 1;
  const source = ts.createSourceFile(file, blobs.toString("utf8", start, offset - 1), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  if (source.parseDiagnostics.length) throw new Error("JSX parser errors in " + file);
  const line = pos => source.getLineAndCharacterOfPosition(pos).line + 1;
  function visit(node, owner) {
    if ((ts.isFunctionDeclaration(node) || ts.isMethodDeclaration(node) || ts.isVariableDeclaration(node)) && node.name) {
      owner = node.name.getText(source);
    }
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      for (const attr of node.attributes.properties) {
        const spread = ts.isJsxSpreadAttribute(attr);
        const name = spread ? "..." : attr.name.getText(source);
        const group = spread ? "展开属性" : /^on[A-Z]/.test(name) ? "事件" :
          /^(?:className|class|style|size|width|height|variant|color)$/.test(name) ? "样式" :
          /^(?:aria-|role$|tabIndex$)/.test(name) ? "无障碍" : "数据或设置";
        const value = spread ? attr.expression.getText(source) : attr.initializer?.getText(source) ?? "true";
        const first = line(attr.getStart(source));
        write([file, first, line(attr.end - 1), owner || "—", node.tagName.getText(source), name, group, value, refs(file, first)]);
        counts.set(group, (counts.get(group) || 0) + 1);
      }
    }
    ts.forEachChild(node, child => visit(child, owner));
  }
  visit(source, "");
}
fs.closeSync(output);
console.log(revision, files.length, Object.fromEntries(counts));
