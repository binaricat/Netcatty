// Index implementations, executable control flow and IPC at the reference commit.
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const {createRequire} = require('node:module');
const root = path.resolve(__dirname, '..');
const reference = path.resolve(process.argv[2] || path.join(root, '../netcatty'));
const ts = createRequire(path.join(reference, 'package.json'))('typescript');
const git = (...args) => execFileSync('git', ['-C', reference, ...args], {maxBuffer: 32e6}).toString();
const rev = git('rev-parse', 'HEAD').trim();
const output = ['原版路径\t起始行\t结束行\t种类\t所属定义\t名称或参数\t起始行对应的分册条目'];
const atLine = require('./source-ledger-references.cjs').sourceReferences(path.join(root, 'research/gap-ledger'));
const counts = new Map();
const shortCircuit = new Set([
  ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken,
  ts.SyntaxKind.AmpersandAmpersandEqualsToken, ts.SyntaxKind.BarBarEqualsToken, ts.SyntaxKind.QuestionQuestionEqualsToken,
]);
const field = s => String(s).replace(/\s+/g, ' ').trim();
let files = 0;
for (const entry of git('ls-tree', '-rz', rev).split('\0').filter(Boolean)) {
  const [meta, file] = entry.split('\t');
  if (!/^(?:components\/|application\/|domain\/|lib\/|infrastructure\/|src\/|electron\/|packages\/|public\/|resources\/|types\/|types\.ts$|App\.tsx$|index\.tsx$)/.test(file)) continue;
  if (!/\.[cm]?[tj]sx?$/.test(file) || /(?:\.d\.ts$|\.(?:test|spec|stories)\.[^.]+$|\/(?:__tests__|__mocks__|tests|fixtures|node_modules|dist|vendor)\/)/i.test(file)) continue;
  const data = fs.readFileSync(path.join(reference, file));
  const blob = createHash('sha1').update('blob ' + data.length + '\0').update(data).digest('hex');
  if (blob !== meta.split(' ')[2]) throw new Error('原版文件与指定版本不符 ' + file);
  const source = ts.createSourceFile(file, data.toString('utf8'), ts.ScriptTarget.Latest, true);
  if (source.parseDiagnostics.length) throw new Error('无法解析 ' + file);
  const line = position => source.getLineAndCharacterOfPosition(position).line + 1;
  const preview = node => node ? field(node.getText(source)).slice(0, 160) : "";
  function record(node, kind, owner, name, end = node.end) {
    const start = line(node.getStart(source));
    output.push([file, start, line(end - 1), kind, owner, name, atLine(file, start)].map(field).join('\t'));
    counts.set(kind, (counts.get(kind) || 0) + 1);
  }
  function visit(node, owner) {
    if (ts.isClassDeclaration(node) && node.name) owner = node.name.getText(source);
    if ((ts.isFunctionDeclaration(node) || ts.isMethodDeclaration(node) || ts.isFunctionExpression(node) || ts.isArrowFunction(node) || ts.isGetAccessor(node) || ts.isSetAccessor(node) || ts.isConstructorDeclaration(node)) && node.body) {
      const declaration = node.name || node.parent.name;
      const name = ts.isConstructorDeclaration(node) ? 'constructor' : declaration?.getText(source);
      if (name) {
        record(node, '具名实现', owner, name);
        owner = owner ? owner + '.' + name : name;
      } else {
        const parent = node.parent;
        const position = ts.isCallExpression(parent) ? parent.expression.getText(source).slice(-100) : ts.SyntaxKind[parent.kind];
        record(node, '匿名实现', owner, position);
      }
    } else if (ts.isIfStatement(node)) {
      record(node, '条件判断', owner, preview(node.expression), node.thenStatement.end);
      if (node.elseStatement) {
        const keyword = node.getChildren(source).find(child => child.kind === ts.SyntaxKind.ElseKeyword);
        record(keyword, '否则分支', owner, preview(node.expression), node.elseStatement.end);
      }
    } else if (ts.isConditionalExpression(node)) {
      record(node, '条件表达式', owner, preview(node.condition));
    } else if (ts.isBinaryExpression(node) && shortCircuit.has(node.operatorToken.kind)) {
      record(node.operatorToken, '短路判断', owner, preview(node.left) + ' ' + node.operatorToken.getText(source), node.end);
    } else if (ts.isForStatement(node) || ts.isForOfStatement(node) || ts.isForInStatement(node)
        || ts.isWhileStatement(node) || ts.isDoStatement(node)) {
      record(node, '循环', owner, ts.SyntaxKind[node.kind] + ' ' + preview(node.condition ?? node.expression));
    } else if (ts.isCatchClause(node)) {
      record(node, '异常处理', owner, preview(node.variableDeclaration));
    } else if (ts.isTryStatement(node) && node.finallyBlock) {
      const keyword = node.getChildren(source).find(child => child.kind === ts.SyntaxKind.FinallyKeyword);
      record(keyword, '结束清理', owner, 'finally', node.finallyBlock.end);
    } else if (ts.isCaseClause(node)) {
      record(node, '分支', owner, node.expression.getText(source));
    } else if (ts.isDefaultClause(node)) {
      record(node, '默认分支', owner, 'default');
    } else if (ts.isCallExpression(node)) {
      const receiver = node.expression.getText(source);
      if (/\b(?:ipcMain|ipcRenderer|contextBridge)\.(?:on|once|handle|handleOnce|invoke|send|sendSync|exposeInMainWorld)$/.test(receiver)) {
        record(node, '进程通信', owner, receiver + ' ' + (node.arguments[0]?.getText(source) || ''));
      }
    }
    ts.forEachChild(node, child => visit(child, owner));
  }
  visit(source, '');
  files++;
}
fs.writeFileSync(path.join(root, 'research/BEHAVIOR-SOURCE-INVENTORY.tsv'), output.join('\n') + '\n');
console.log(rev, files, Object.fromEntries(counts));
