// Index the original hook's actual state initializers and reads/writes, so settings
// owned by shared windows stay visible even when a settings screen has no switch.
const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");

const root = path.resolve(__dirname, "..");
const upstream = path.resolve(process.argv[2] || path.join(root, "../netcatty"));
const ts = createRequire(path.join(upstream, "package.json"))("typescript");
const original = "application/state/useSettingsState.ts";
const file = ts.createSourceFile(original, fs.readFileSync(path.join(upstream, original), "utf8"), ts.ScriptTarget.Latest, true);
const line = node => file.getLineAndCharacterOfPosition(node.getStart(file)).line + 1;
const visit = (node, callback) => {
  callback(node);
  ts.forEachChild(node, child => visit(child, callback));
};
const references = new Map();
const settings = [];
visit(file, node => {
  if (ts.isIdentifier(node)) {
    const lines = references.get(node.text) || new Set();
    lines.add(line(node));
    references.set(node.text, lines);
  }
  if (!ts.isVariableDeclaration(node) || !ts.isArrayBindingPattern(node.name) || !node.initializer ||
      !ts.isCallExpression(node.initializer) || node.initializer.expression.getText(file) !== "useState") return;
  const [state, setter] = node.name.elements.map(binding => binding.getText(file));
  const keys = new Set();
  visit(node.initializer, child => {if (ts.isIdentifier(child) && child.text.startsWith("STORAGE_KEY_")) keys.add(child.text);});
  settings.push({state, setter, keys, start:line(node), init:node.initializer.getText(file)});
});

const model = "crates/netcatty-domain/src/models/settings.rs";
function structFields(file, name) {
  const lines = fs.readFileSync(path.join(root,file), "utf8").split("\n");
  const start = lines.findIndex(line => line.startsWith("pub struct "+name+" {"));
  if (start < 0) throw Error(name+" not found");
  const end = lines.findIndex((line,index) => index>start && line.startsWith("}"));
  const fields = new Map();
  for (let i=start+1;i<end;i++) {
    const match = lines[i].match(/^\s*pub (\w+):/);
    if(match) fields.set(match[1], i+1);
  }
  return fields;
}
const fields=structFields(model, "AppSettings");
const windowSource="app/src/chrome/settings/mod.rs";
const windowFields=structFields(windowSource, "SettingsState");
const recordingSource="app/src/runtime/rdp_vnc_runtime/recording_store.rs";
const recordingLines=fs.readFileSync(path.join(root,recordingSource),"utf8").split("\n");
const snake = name => name.replace(/([a-z0-9])([A-Z])/g,"$1_$2").replace(/([A-Z])([A-Z][a-z])/g,"$1_$2").toLowerCase();
// The native model drops "Id" from several persisted names.
const aliases = {
  terminalThemeId:"terminal_theme", terminalThemeDarkId:"terminal_theme_dark",
  terminalThemeLightId:"terminal_theme_light", terminalFontFamilyId:"terminal_font_family",
  customAccentRecord:"custom_accent", terminalFontSizeRecord:"terminal_font_size",
  windowOpacityRecord:"window_opacity", globalDefaultProxyProfileId:"default_proxy_profile_id"
};
const windowAliases = { isHotkeyRecording:"recording_shortcut_id", sshTransportIdleTtlMs:"sftp_idle_ttl",
  sessionLogsTimestampsEnabled:"session_logs_timestamps", httpNetworkProxy:"network_proxy_mode",
  appLockSettings:"app_lock_enabled" };
const columns=["原版设置名","原版修改函数","原版定义","原版初始值和读取逻辑","初始化直接引用的存储常量","原版读取或发布行","原版修改函数出现行","新版通用设置结构的对应字段（需另验）","字段定义位置","新版设置窗口的字段（部分为组合设置的一个字段）","设置窗口定义位置","新版专用读取位置"];
const rows=[columns];
for (const {state,setter,keys,start,init} of settings) {
  const field=aliases[state] || snake(state);
  const windowField=windowAliases[state] || snake(state);
  const recording=recordingLines.findIndex(line=>line.includes('get("'+state+'")'));
  rows.push([state,setter,original+":"+start,init,[...keys].join(", "),
    [...references.get(state)].join(", "),[...references.get(setter)].join(", "),
    fields.has(field) ? field : "需到专用设置或窗口状态核对",fields.has(field) ? model+":"+fields.get(field) : "—",
    windowFields.has(windowField)?windowField:"—",windowFields.has(windowField)?windowSource+":"+windowFields.get(windowField):"—",
    recording>=0?recordingSource+":"+(recording+1):"—"]);
}
const escape = v => String(v).replace(/\t/g,"\\t").replace(/\r?\n/g,"\\n");
fs.writeFileSync(path.join(root,"research/SETTINGS-STATE-COVERAGE.tsv"),rows.map(row=>row.map(escape).join("\t")).join("\n")+"\n");
console.log(settings.length+" original settings, "+rows.slice(1).filter(r=>r[8]!=="—").length+" native model fields located, "+rows.slice(1).filter(r=>r[10]!=="—").length+" settings-window fields, "+rows.slice(1).filter(r=>r[11]!=="—").length+" recording read paths");
