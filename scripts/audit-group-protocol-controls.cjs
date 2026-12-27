// List every authored control in both group protocol panels with its actual
// conditions, inherited inputs, handlers, and styling. The row links back to the
// original component; a source match alone cannot attest to native behavior.
const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");
const root = path.resolve(__dirname, "..");
const upstream = path.resolve(process.argv[2] || path.join(root, "../netcatty"));
const ts = createRequire(path.join(upstream, "package.json"))("typescript");
const rows = [["原版位置", "元素", "文案、标签或占位提示", "祖先条件", "数据来源和绑定", "事件和处理", "样式和尺寸"]];
const names = new Set(["button", "input", "textarea", "label", "select", "option"]);
const flatten = value => value.replace(/\s+/g," ").trim();
for (const name of ["GroupProtocolCredentialsSection","GroupSshSettingsSection"]) {
  const relative = "components/"+name+".tsx";
  const source = ts.createSourceFile(relative,fs.readFileSync(path.join(upstream,relative),"utf8"),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);
  const text = node=> flatten(node.getText(source));
  const line = node=> source.getLineAndCharacterOfPosition(node.getStart(source)).line+1;
  const conditions = node => {
    const out=[];
    for (let cur=node;cur.parent;cur=cur.parent) {
      const p=cur.parent;
      if (ts.isConditionalExpression(p) && cur!==p.condition) out.push((cur===p.whenFalse?"!(":"(")+text(p.condition)+")");
      if (ts.isBinaryExpression(p) && p.right===cur && [ts.SyntaxKind.AmpersandAmpersandToken,ts.SyntaxKind.BarBarToken].includes(p.operatorToken.kind))
        out.push((p.operatorToken.kind===ts.SyntaxKind.BarBarToken?"!(":"(")+text(p.left)+")");
      if (ts.isIfStatement(p) && p.expression!==cur) out.push((p.elseStatement===cur?"!(":"(")+text(p.expression)+")");
    }
    return out.reverse().join(" && ");
  };
  const visit=node=>{
    if(ts.isJsxOpeningElement(node)||ts.isJsxSelfClosingElement(node)) {
      const tag=node.tagName.getText(source);
      const attrs=node.attributes.properties.filter(ts.isJsxAttribute);
      const filter=regex=>attrs.filter(a=>regex.test(a.name.getText(source))).map(text).join(" | ");
      const events=filter(/^on[A-Z]/);
      if (names.has(tag)||events||filter(/^(?:label|hint|aria-label|placeholder)$/)||/^(?:HostDetails|IdentitySuggest|Field|Form|Setting|Toggle|Switch|Button|Input|Combobox|Select|Tooltip|Section|Collapsible)/.test(tag)) {
        let label=filter(/^(?:aria-label|title|placeholder|hint|label|description)$/);
        if (!label && ts.isJsxElement(node.parent)) {
          label=node.parent.children.filter(n=>ts.isJsxText(n) || (ts.isJsxExpression(n)&&n.expression&&
            ![ts.SyntaxKind.JsxElement,ts.SyntaxKind.JsxSelfClosingElement].includes(n.expression.kind) &&
            !n.expression.getText(source).includes("<"))).map(text).filter(Boolean).join(" ");
        }
        rows.push([relative+":"+line(node),tag,label,conditions(node),filter(/^(?:value|checked|disabled|defaultValue|aria-selected|data-[\w-]+|type|min|max|step|items|options)$/),events,filter(/^(?:className|style|size|variant|width|height)$/)]);
      }
    }
    ts.forEachChild(node,visit);
  };
  visit(source);
}
fs.writeFileSync(path.join(root,"research/GROUP-PROTOCOL-CONTROLS.tsv"),rows.map(r=>r.map(v=>String(v).replace(/\t/g,"\\t").replace(/\r?\n/g,"\\n")).join("\t")).join("\n")+"\n");
console.log(rows.length-1,"original control and section declarations");
