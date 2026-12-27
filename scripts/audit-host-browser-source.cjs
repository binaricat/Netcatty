// Index commands, event hookups and CSS rules from the pinned browser source.
const fs = require('node:fs');
const path = require('node:path');
const {execFileSync} = require('node:child_process');
const {createRequire} = require('node:module');
const root = path.resolve(__dirname, '..');
const source = path.resolve(process.argv[2] || path.join(root, '../netcatty'));
const revision = execFileSync('git', ['-C', source, 'rev-parse', 'HEAD'], {encoding: 'utf8'}).trim();
const deps = createRequire(path.join(source, 'package.json'));
const ts = deps('typescript');
const css = deps('postcss');
const html = deps('parse5');
const ledger = require('./source-ledger-references.cjs').sourceReferences(path.join(root, 'research/gap-ledger'));
const folder = 'electron/hostBrowser/';
const names = execFileSync('git', ['-C', source, 'ls-tree', '-r', '--name-only', revision, folder], {encoding: 'utf8'}).trim().split('\n')
  .filter(name => !name.includes('/fixtures/') && !name.includes('.test.') && /\.(?:c?js|css|html)$/.test(name));
const rows = [['原版文件','起始行','结束行','类型','对象','行为、事件或样式声明','分册原文']];
const add = (name, first, last, kind, owner, detail) => rows.push([name,first,last,kind,owner,detail,ledger(name,first)]);
for (const name of names) {
  const body = execFileSync('git',['-C',source,'show',revision+':'+name],{encoding:'utf8'});
  if (name.endsWith('.css')) {
    css.parse(body).walkRules(rule => {
      const conditions = [];
      for(let parent=rule.parent;parent;parent=parent.parent) {
        if(parent.type==='atrule') conditions.unshift('@'+parent.name+' '+parent.params);
      }
      const fields = rule.nodes.filter(node => node.type==='decl').map(node => node.prop+': '+node.value+(node.important?' !important':''));
      add(name,rule.source.start.line,rule.source.end.line,'样式',conditions.concat(rule.selector).join(' / '),fields.join(' · '));
    });
  } else if(name.endsWith('.html')) {
    function visit(node) {
      const at=node.sourceCodeLocation, attrs=Object.fromEntries((node.attrs||[]).map(attr=>[attr.name,attr.value]));
      if(at && node.tagName && (attrs.id || ['form','button','input','select','label','dialog'].includes(node.tagName))) {
        add(name,at.startLine,at.endLine,'页面控件',node.tagName+(attrs.id?'#'+attrs.id:''),Object.entries(attrs).filter(([k])=>k!=='id').map(([k,v])=>k+'='+v).join(' · '));
      }
      for(const child of node.childNodes||[])visit(child);
      if(node.content)visit(node.content);
    }
    visit(html.parse(body,{sourceCodeLocationInfo:true}));
  } else {
    const doc=ts.createSourceFile(name,body,ts.ScriptTarget.Latest,true,ts.ScriptKind.JS);
    if(doc.parseDiagnostics.length)throw Error(name);
    function note(node,kind,owner,detail) {
      const line=offset=>doc.getLineAndCharacterOfPosition(offset).line+1;
      add(name,line(node.getStart(doc)),line(node.getEnd()-1),kind,owner,detail);
    }
    function visit(node) {
      if(ts.isCaseClause(node) && ts.isStringLiteral(node.expression)) {
        note(node,'分支命令',node.parent.parent.expression.getText(doc),node.expression.text);
      } else if(ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)) {
        const method=node.expression.name.text;
        if(['on','once','addEventListener','handle','invoke','send','removeListener','setWindowOpenHandler','setPermissionRequestHandler','setPermissionCheckHandler','onBeforeSendHeaders','onHeadersReceived'].includes(method)) {
          const first=node.arguments[0];
          const detail=first && (ts.isStringLiteralLike(first)||ts.isIdentifier(first)) ? first.getText(doc) : method;
          note(node,'事件或消息',node.expression.getText(doc),detail);
        }
      } else if(ts.isFunctionDeclaration(node) && node.name) {
        note(node,'函数',node.name.text,node.parameters.map(arg=>arg.getText(doc)).join(', '));
      } else if(ts.isVariableDeclaration(node) && node.initializer && (ts.isArrowFunction(node.initializer)||ts.isFunctionExpression(node.initializer))) {
        note(node,'函数',node.name.getText(doc),node.initializer.parameters.map(arg=>arg.getText(doc)).join(', '));
      }
      ts.forEachChild(node,visit);
    }
    visit(doc);
  }
}
if(new Set(rows.slice(1).map(row=>row[0])).size!==names.length)throw Error('有原版实现文件没有条目');
const file=path.join(root,'research/HOST-BROWSER-SOURCE.tsv');
fs.writeFileSync(file,rows.map(row=>row.map(cell=>String(cell).replace(/[\t\r\n]+/g,' ')).join('\t')).join('\n')+'\n');
console.log(names.length+' files, '+(rows.length-1)+' records at '+revision);
