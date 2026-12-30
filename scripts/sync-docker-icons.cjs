// Copy the original Docker image matching order, tile colors and shipped artwork.
const fs = require('node:fs');
const path = require('node:path');
const {createRequire} = require('node:module');
const app = path.resolve(__dirname, '../app');
const source = path.resolve(process.argv[2] || path.join(app, '../../netcatty'));
const deps = createRequire(path.join(source, 'package.json'));
deps('tsx/cjs');
const ts = deps('typescript');
const modulePath = path.join(source, 'domain/systemManager/dockerImageIcons.ts');
const {resolveDockerIconPresentation, dockerIconTileStyle} = deps(modulePath);
const code = ts.createSourceFile(modulePath, fs.readFileSync(modulePath, 'utf8'), ts.ScriptTarget.Latest, true);
const variables = code.statements.filter(ts.isVariableStatement).flatMap(s => [...s.declarationList.declarations]);
const rules = variables.find(d => d.name.getText(code) === 'IMAGE_ICON_RULES').initializer.elements;
const target = path.join(app, 'assets/docker-icons');
fs.mkdirSync(target, {recursive:true});
const names = new Set();
function presentation(id) {
  const result = resolveDockerIconPresentation(id);
  const filename = path.basename(decodeURIComponent(result.iconUrl));
  names.add(filename);
  const color = dockerIconTileStyle(result.displayIconId).background;
  if (!/^#[0-9a-f]{6}$/i.test(color)) throw new Error('Unexpected icon color ' + color);
  return {path:'docker-icons/' + filename, background:parseInt(color.slice(1),16)};
}
const data = {fallback:presentation('container'), rules:rules.map(r => {
  const props = Object.fromEntries(r.properties.map(p => [p.name.getText(code),p.initializer]));
  const regex = props.pattern.getText(code);
  if (!regex.startsWith('/') || !regex.endsWith('/i')) throw new Error('Unsupported pattern ' + regex);
  let pattern = regex.slice(1,-2).replaceAll('\\/', '/');
  // After "java" the required ASCII word boundary already rules out "script".
  pattern = pattern.replace(String.raw`\bjava(?!script)\b`, String.raw`(?-u:\b)java(?-u:\b)`);
  const excluded = /^(\w+)\(\?!(\w+)\)$/.exec(pattern);
  const restriction = excluded ? {literal:excluded[1], exclude_suffix:excluded[2]} : {};
  return {pattern:excluded ? excluded[1] : pattern, ...restriction, ...presentation(props.icon.text)};
})};
for (const file of [...names, 'NOTICE.md']) fs.copyFileSync(path.join(source, 'public/docker-icons', file),path.join(target,file));
fs.writeFileSync(path.join(target, 'rules.json'), JSON.stringify(data, null, 2) + '\n');
console.log(data.rules.length, 'rules;', names.size, 'bundled images');
