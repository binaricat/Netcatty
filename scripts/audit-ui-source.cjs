// Index explicit UI declarations at the pinned Electron revision. Source locations
// can be checked independently of old ledger coverage and native rendering.
const { execFileSync } = require('node:child_process');
const { createHash } = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { createRequire } = require('node:module');
const root = path.resolve(__dirname, '..');
const reference = path.resolve(process.argv[2] || path.join(root, '../netcatty'));
const deps = createRequire(path.join(reference, 'package.json'));
const ts = deps('typescript');
const css = deps('postcss');
const html = deps('parse5');
const git = (...args) => execFileSync('git', ['-C', reference, ...args], { maxBuffer: 32e6 }).toString();
const version = git('rev-parse', 'HEAD').trim();
const tree = git('ls-tree', '-rz', 'HEAD').split('\0').filter(Boolean);
const atLine = require('./source-ledger-references.cjs').sourceReferences(path.join(root, 'research/gap-ledger'));
const rows = [];
let inspected = 0;
function note(file, a, b, kind, owner, value) {
  const compact = String(value).replace(/\s+/g, ' ').trim().slice(0, 130);
  rows.push([file, a, b, kind, owner, compact, atLine(file, a)].map(v => String(v).replace(/\s+/g, ' ').trim()).join('\t'));
}
function indexCss(file, text, offset = 0) {
  css.parse(text, { from: file }).walk(node => {
    const where = node.source;
    if (!where || !['rule', 'decl', 'atrule'].includes(node.type)) return;
    const parent = node.parent.selector || node.parent.name || '';
    const kind = {rule:'CSS 选择器',decl:'CSS',atrule:'CSS 指令'}[node.type];
    const value = node.type === 'decl' ? node.prop + ': ' + node.value :
      node.type === 'rule' ? node.selector : '@' + node.name + ' ' + node.params;
    note(file, offset + where.start.line, offset + where.end.line, kind, parent, value);
  });
}
function indexHtml(file, text) {
  const document = html.parse(text, {sourceCodeLocationInfo:true});
  function visit(node) {
    const pos=node.sourceCodeLocation;
    if (node.tagName && pos?.startTag) {
      const tag=pos.startTag;
      note(file,tag.startLine,tag.endLine,'HTML 元素',node.tagName,text.slice(tag.startOffset,tag.endOffset));
      for (const attr of node.attrs || []) {
        const p=pos.attrs?.[attr.name];
        if (p && /^(?:on|style$|class$|role$|aria-|tabindex$|hidden$|disabled$)/.test(attr.name))
          note(file,p.startLine,p.endLine,'HTML 属性',node.tagName,attr.name+'='+attr.value);
      }
      if (node.tagName==='style') {
        for (const child of node.childNodes || []) if(child.value && child.sourceCodeLocation)
          indexCss(file,child.value,child.sourceCodeLocation.startLine-1);
      }
    }
    for (const child of node.childNodes || []) visit(child);
    if (node.content) visit(node.content);
  }
  visit(document);
}
for (const object of tree) {
  const [meta, file] = object.split('\t');
  if (!/\.(?:[cm]?[jt]sx?|s?css|html)$/i.test(file)) continue;
  if (!/^(?:components\/|application\/|domain\/|lib\/|infrastructure\/|electron\/|packages\/|examples\/plugins\/|public\/|resources\/|src\/|App\.tsx$|index\.(?:tsx|css|html)$)/.test(file)) continue;
  if (/\.(?:test|spec|stories)\.[^.]+$|\/(?:fixtures|__tests__|__mocks__)\//i.test(file)) continue;
  const buf = fs.readFileSync(path.join(reference, file));
  const hash = createHash('sha1').update('blob ' + buf.length + '\0').update(buf).digest('hex');
  if (hash !== meta.split(' ')[2]) throw new Error('原版工作文件与提交版本不同 ' + file);
  const text = buf.toString('utf8');
  inspected++;
  if (/\.s?css$/.test(file)) {
    indexCss(file,text);
    continue;
  }
  if (file.endsWith('.html')) {
    indexHtml(file,text);
    continue;
  }
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true);
  if (source.parseDiagnostics.length) throw new Error('无法解析 ' + file);
  const line = pos => source.getLineAndCharacterOfPosition(pos).line + 1;
  function visit(n) {
    if (ts.isJsxOpeningElement(n) || ts.isJsxSelfClosingElement(n)) {
      note(file,line(n.getStart(source)),line(n.end-1),'JSX 元素',n.tagName.getText(source),n.getText(source));
    } else if (ts.isJsxAttribute(n)) {
      const name = n.name.getText(source);
      const kind = /^on[A-Z]/.test(name) ? '界面事件' : /^(className|style|classNames|styles)$/.test(name) ? '组件样式' : /^(role|aria-.+|tabIndex|open|defaultOpen|disabled|hidden|placement|align|side|sideOffset|orientation|variant|size)$/.test(name) ? '界面状态与布局属性' : null;
      if (kind) {
        const element = n.parent.parent.tagName.getText(source);
        note(file, line(n.getStart(source)), line(n.end - 1), kind, element, n.getText(source));
      }
    } else if (ts.isCallExpression(n)) {
      const callee = n.expression.getText(source);
      if (/^(cva|cn|clsx|classNames|tv)$/.test(callee)) {
        note(file, line(n.getStart(source)), line(n.end - 1), '样式组合', callee, n.getText(source));
      } else if (/\.(addEventListener|removeEventListener)$/.test(callee)) {
        note(file, line(n.getStart(source)), line(n.end - 1), '事件监听', callee, n.arguments[0]?.getText(source) || '');
      }
    }
    ts.forEachChild(n, visit);
  }
  visit(source);
}
const heading = '原版文件\t起始行\t结束行\t声明类型\t元素或选择器\t源码摘要（最多130字符）\t起始行对应的分册条目\n';
fs.writeFileSync(path.join(root, 'research/UI-SOURCE-INVENTORY.tsv'), heading + rows.join('\n') + '\n');
console.log(version, inspected + ' 个原版实现文件', rows.length + ' 处显式声明');
