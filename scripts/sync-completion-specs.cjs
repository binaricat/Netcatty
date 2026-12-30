// Extract the static suggestions the Electron bridge makes available for each target OS.
const fs = require('node:fs');
const path = require('node:path');
const { gzipSync } = require('node:zlib');
const root = path.resolve(process.argv[2] || '../netcatty');
const electron = path.join(root, 'electron');
const { registerFigSpecHandlers } = require(path.join(electron, 'main/registerBridges.cjs'));
const output = path.resolve(__dirname, '../crates/netcatty-terminal/assets/autocomplete');
const handlers = {};
registerFigSpecHandlers({handle(key, fn) { handlers[key] = fn; }}, electron);
function entries(value) { return value ? (Array.isArray(value) ? value : [value]) : []; }
function labels(item, argument = false) {
  const name = typeof item === 'string' ? item : item?.name;
  const description = typeof item?.description === 'string' ? item.description : '';
  // wscat's AMQP name has a stray trailing tab. Preserve the protocol
  // without sending a keystroke or making the entire row unselectable.
  return entries(name).map(n => argument && typeof n === 'string' ? n.replace(/\t+$/, '') : n)
    .filter(n => typeof n === 'string' && n && !/[\x00-\x1f]/.test(n)).map(n => [n, description]);
}
function argumentLabels(args) {
  // Fig shows only the primary spelling for an argument, unlike flags.
  return entries(args).flatMap(a => entries(a.suggestions)).map(value => labels(value, true)[0]).filter(Boolean);
}
function subcommandLabels(sub) {
  // An explicit empty name is the default action (e.g. Graphite log).
  return sub?.name === '' ? [['', sub.description || '']] : labels(sub);
}
function compact(node) {
  if (!node || typeof node !== 'object') return {};
  const result = {};
  // The flattened subcommand and option lists include aliases.
  // Preserve Fig's primary display names and declaration order for previews.
  const preview = entries(node.subcommands).map(sub => subcommandLabels(sub)[0]?.[0]).filter(name => name !== undefined).slice(0, 10);
  if (preview.length) result.c = preview;
  for (const sub of entries(node.subcommands)) {
    const child = compact(sub);
    for (const [name, description] of subcommandLabels(sub)) {
      (result.s ||= {})[name] = { ...child, ...(description && {d:description}) };
    }
  }
  function paths(args) {
    const kinds = entries(args).flatMap(a => entries(a.template));
    return kinds.includes('filepaths') ? 'files' : kinds.includes('folders') ? 'folders' : undefined;
  }
  if (paths(node.args)) result.p = paths(node.args);
  const optionGroups = [];
  const seenOptions = new Set();
  let offset = 0;
  for (const option of entries(node.options)) {
    const names = labels(option);
    if (names.length) optionGroups.push([offset, offset + names.length]);
    offset += names.length;
    // resolveSpecContext uses the first declaration of a given alias.
    const firstNames = names.filter(([key]) => !seenOptions.has(key));
    for (const [key] of names) seenOptions.add(key);
    const first = entries(option.args)[0];
    if (first?.isOptional) {
      if (option.netcattyOptionalArgAttached === true) {
        const values = entries(first.suggestions).map(v => labels(v)[0]).filter(Boolean);
        if (values.length) for (const [name] of names) (result.t ||= {})[name] = values;
      }
      continue;
    }
    const options = argumentLabels(option.args);
    const path = paths(option.args);
    if (first) {
      for (const [key] of firstNames) (result.v ||= {})[key] = { ...(options.length && { a: options }), ...(path && {p:path}) };
    }
  }
  const options = entries(node.options).flatMap(option => labels(option));
  const args = argumentLabels(node.args);
  if (optionGroups.length) result.i = optionGroups;
  if (options.length) result.o = options;
  if (args.length) result.a = args;
  return result;
}
(async () => {
  const chunks = [], index = {}, seen = new Map();
  let offset = 0;
  for (const os of ['linux','macos']) {
    // Prefix completion uses bridge order. Sort only the binary pack so
    // changes in listing order don't move every compressed entry.
    const names = await handlers['netcatty:figspec:list'](null, os);
    const locations = new Map();
    for (const name of [...names].sort()) {
      const raw = await handlers['netcatty:figspec:load'](null, name, os);
      // Aliases like hub use git's subcommands after a space, but the
      // bare executable is not an exact match for the loaded spec name.
      const data = compact(raw);
      if (!labels(raw).some(([label]) => label.toLowerCase() === name.toLowerCase())) delete data.c;
      const encoded = JSON.stringify(data);
      if (!seen.has(encoded)) {
        const bytes = gzipSync(encoded, {level:9});
        chunks.push(bytes);
        seen.set(encoded, [offset, bytes.length]);
        offset += bytes.length;
      }
      locations.set(name, seen.get(encoded));
    }
    index[os] = Object.fromEntries(names.map(name => [name, locations.get(name)]));
  }
  fs.writeFileSync(path.join(output, 'index.json'), JSON.stringify(index));
  fs.writeFileSync(path.join(output, 'specs.gzpack'), Buffer.concat(chunks));
  const source = path.join(root, 'components/terminal/autocomplete');
  const { COMMAND_DESCRIPTIONS } = await import(require('node:url').pathToFileURL(path.join(source,'commandDescriptions.ts')));
  for (const [locale, key] of [['zh-CN','zhCN'],['zh-TW','zhTW']]) {
    const translations = JSON.parse(fs.readFileSync(path.join(source, 'descriptions.' + locale + '.json'),'utf8'));
    const commands = Object.fromEntries(Object.entries(COMMAND_DESCRIPTIONS).map(([name,entry])=>[name,entry[key] || entry.en]));
    fs.writeFileSync(path.join(output, locale + '.json.gz'),gzipSync(JSON.stringify({translations,commands}),{level:9}));
  }
  fs.copyFileSync(path.join(root, 'node_modules/@withfig/autocomplete/LICENSE'), path.join(output, 'FIG-LICENSE'));
})().catch(error => { console.error(error); process.exitCode=1; });
