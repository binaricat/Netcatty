// Build-time only. A stylesheet being bundled does not mean all its variables
// reach every component. Follow actual JSX parents back to the registration
// and intersect the guaranteed classes on *every* path.
import ts from 'typescript';
import { readFile, realpath } from 'node:fs/promises';
import { join, posix, sep } from 'node:path';
import { compileRules } from './style.mjs';

const sdk = '@netcatty/plugin-sdk/host-react';
function declaration(checker, name) {
  if (!name || !ts.isIdentifier(name)) return;
  const declarations = checker.getSymbolAtLocation(name)?.declarations;
  if (declarations?.length === 1) return declarations[0];
}

function imported(checker, name) {
  const d = declaration(checker, name);
  if (!d) return;
  if (ts.isImportSpecifier(d))
    return [d.parent.parent.parent.moduleSpecifier.text, (d.propertyName ?? d.name).text];
  if (ts.isImportClause(d)) return [d.parent.moduleSpecifier.text, 'default'];
}

export function importedBinding(checker, tag, source, name) {
  const pair = imported(checker, tag);
  return pair?.[0] === source && pair[1] === name;
}

// Recognize the two direct React.lazy forms, including the customary
// .then(m => ({ default: m.Named })) projection. Never evaluate the loader.
function lazyImport(checker, decl) {
  if (!decl || !ts.isVariableDeclaration(decl) || !(decl.parent.flags & ts.NodeFlags.Const)) return;
  const call = decl.initializer;
  if (!call || !ts.isCallExpression(call) || !importedBinding(checker, call.expression, 'react', 'lazy'))
    return;
  const load = call.arguments[0];
  if (!load || !ts.isArrowFunction(load) || !ts.isCallExpression(load.body)) return;
  let request = load.body;
  let exported = 'default';
  if (ts.isPropertyAccessExpression(request.expression) && request.expression.name.text === 'then') {
    const project = request.arguments[0];
    if (!project || !ts.isArrowFunction(project) || !ts.isParenthesizedExpression(project.body)) return;
    const obj = project.body.expression;
    if (!ts.isObjectLiteralExpression(obj) || obj.properties.length !== 1) return;
    const item = obj.properties[0];
    if (
      !ts.isPropertyAssignment(item) ||
      item.name.getText() !== 'default' ||
      !ts.isPropertyAccessExpression(item.initializer) ||
      declaration(checker, item.initializer.expression) !== project.parameters[0]
    )
      return;
    exported = item.initializer.name.text;
    request = request.expression.expression;
  }
  if (
    ts.isCallExpression(request) &&
    request.expression.kind === ts.SyntaxKind.ImportKeyword &&
    request.arguments.length === 1 &&
    ts.isStringLiteral(request.arguments[0])
  )
    return [request.arguments[0].text, exported];
}

function functionId(fn) {
  if (!fn?.name || !ts.isFunctionDeclaration(fn) || !ts.isSourceFile(fn.parent)) return;
  const name = fn.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword) ? 'default' : fn.name.text;
  return fn.getSourceFile().fileName + '#' + name;
}

function localFile(file, request) {
  if (request?.startsWith('./') || request?.startsWith('../'))
    return posix.join(posix.dirname(file), request);
}

function target(checker, tag, files) {
  const decl = declaration(checker, tag);
  const direct = functionId(decl);
  if (direct) return direct;
  const ref = imported(checker, tag) ?? lazyImport(checker, decl);
  if (!ref) return;
  const path = localFile(tag.getSourceFile().fileName, ref[0]);
  if (!path) return;
  const matches = [path, path + '.tsx', path + '.jsx'].filter((name) => files.has(name));
  if (matches.length === 1) return matches[0] + '#' + ref[1];
}

// Ignore conditional, ambiguous or redeclared variables, even if a second
// selector would only match another view. This check proves syntax under the
// two default palettes, not the runtime state of a selector.
function definitions(rules) {
  const result = new Map();
  for (const rule of rules) {
    const tests = rule.chain[0][0];
    const single =
      !rule.target &&
      !rule.conditions.length &&
      rule.chain.length === 1 &&
      tests.length === 1 &&
      tests[0][0] === 'class';
    for (const [name, value] of rule.declarations) {
      if (!name.startsWith('--')) continue;
      result.set(name, !result.has(name) && single ? { token: tests[0][1], value } : null);
    }
  }
  // Custom properties are computed at the element defining them. Never
  // resolve an outer variable against a value introduced by a descendant.
  // Leave cross-scope dependencies and CSS redefinitions of theme tokens
  // for review rather than pretending the classes are one declaration.
  for (const [name, def] of result) {
    if (!def) continue;
    for (const [, dep] of def.value.matchAll(/var\(\s*(--[\w-]+)/gi)) {
      if (result.has(dep) && result.get(dep)?.token !== def.token) result.set(name, null);
    }
  }
  return result;
}

function ancestry(node, checker, sheet) {
  const tokens = new Set();
  for (let n = node; n; n = n.parent) {
    if (ts.isFunctionDeclaration(n)) {
      const owner = functionId(n);
      if (owner) return { owner, tokens };
      return;
    }
    if (
      ts.isArrowFunction(n) &&
      ts.isCallExpression(n.parent) &&
      n.parent.arguments[2] === n &&
      importedBinding(checker, n.parent.expression, sdk, 'registerHostReactView')
    ) {
      const css = imported(checker, n.parent.arguments[3]);
      if (css?.[1] === 'default' && localFile(n.getSourceFile().fileName, css[0]) === sheet)
        return { tokens };
      return;
    }
    if (
      ts.isArrowFunction(n) &&
      !(
        ts.isCallExpression(n.parent) &&
        ts.isPropertyAccessExpression(n.parent.expression) &&
        n.parent.expression.name.text === 'map'
      )
    )
      return;
    if (
      ts.isVariableDeclaration(n) ||
      ts.isPropertyAssignment(n) ||
      ts.isFunctionExpression(n) ||
      ts.isMethodDeclaration(n) ||
      (ts.isJsxAttribute(n) && n !== node)
    )
      return;
    if (
      ts.isCallExpression(n) &&
      !(
        ts.isPropertyAccessExpression(n.expression) &&
        n.expression.name.text === 'map' &&
        n.arguments.length &&
        ts.isArrowFunction(n.arguments[0])
      )
    )
      return;
    if (!ts.isJsxElement(n) && !ts.isJsxSelfClosingElement(n)) continue;
    const el = ts.isJsxElement(n) ? n.openingElement : n;
    if (!/^[a-z]/.test(el.tagName.getText())) {
      // Unknown wrappers can move their children, notably into a portal.
      if (
        !importedBinding(checker, el.tagName, 'react', 'Suspense') &&
        !importedBinding(checker, el.tagName, sdk, 'PluginSplitPane')
      )
        return;
      continue;
    }
    for (const prop of el.attributes.properties) {
      if (ts.isJsxSpreadAttribute(prop)) return;
      if (prop.name.getText() === 'className' && prop.initializer && ts.isStringLiteral(prop.initializer))
        for (const key of prop.initializer.text.split(/\s+/)) tokens.add(key);
      if (prop !== node && prop.name.getText() === 'style') {
        const expr = prop.initializer?.expression;
        if (
          !expr ||
          !ts.isObjectLiteralExpression(expr) ||
          expr.properties.some(
            (item) => !ts.isPropertyAssignment(item) || !item.name.text || item.name.text.startsWith('--'),
          )
        )
          return;
      }
    }
  }
}

export async function styleScopes(source, inputs) {
  const sheets = inputs.filter((f) => f.endsWith('.css') && !f.includes('node_modules/'));
  if (sheets.length !== 1) return;
  const sheet = sheets[0];
  if (
    posix.normalize(sheet) !== sheet ||
    sheet.startsWith('../') ||
    /[:\\]/.test(sheet) ||
    posix.isAbsolute(sheet)
  )
    return;
  const file = await realpath(join(source, sheet));
  if (!file.startsWith((await realpath(source)) + sep)) return;
  const vars = definitions(compileRules(await readFile(file, 'utf8'), sheet));
  if (!vars.size) return;
  const files = new Set(inputs);
  const parents = new Map(),
    aliases = new Map(),
    pending = [];
  const resolved = new Map();
  function inherited(context, depth = 0) {
    if (!context || depth >= 24) return null;
    const { owner, tokens } = context;
    if (!owner) return tokens;
    if (!parents.has(owner)) return null;
    if (!resolved.has(owner)) {
      resolved.set(owner, null); // cycles are not provable
      let common;
      for (const parent of parents.get(owner)) {
        const path = inherited(parent, depth + 1);
        if (!path) return null;
        common = common ? common.intersection(path) : path;
      }
      resolved.set(owner, common);
    }
    const inheritedTokens = resolved.get(owner);
    return inheritedTokens && new Set([...tokens, ...inheritedTokens]);
  }
  return {
    escaped(node, getChecker) {
      // Passing a component as a value (including a registration without a
      // JSX callback) loses its parent chain. Invalidate all uses of it.
      const p = node.parent;
      if (
        ts.isJsxOpeningElement(p) ||
        ts.isJsxClosingElement(p) ||
        ts.isJsxSelfClosingElement(p) ||
        ts.isImportSpecifier(p) ||
        ts.isImportClause(p) ||
        p.name === node ||
        !/\.[jt]sx$/.test(node.getSourceFile().fileName)
      )
        return;
      const id = target(getChecker(), node, files);
      if (!id) return;
      if (ts.isExportAssignment(p) && !p.isExportEquals)
        aliases.set(node.getSourceFile().fileName + '#default', id);
      else parents.set(id, [null]);
    },
    child(node, getChecker) {
      if (!/^[A-Z]/.test(node.tagName.getText())) return;
      const checker = getChecker();
      const id = target(checker, node.tagName, files);
      if (!id) return;
      if (!parents.has(id)) parents.set(id, []);
      parents
        .get(id)
        .push(ancestry(ts.isJsxSelfClosingElement(node) ? node.parent : node.parent.parent, checker, sheet));
    },
    defer(prop, getChecker, check) {
      pending.push([ancestry(prop, getChecker(), sheet), check]);
    },
    finish() {
      for (const [alias, id] of aliases) {
        if (parents.has(alias) && alias !== id)
          parents.set(id, [...(parents.get(id) ?? []), ...parents.get(alias)]);
      }
      for (const [context, check] of pending) {
        const classes = inherited(context);
        const declarations = [];
        for (const [name, def] of vars)
          if (def && classes?.has(def.token)) declarations.push([name, def.value]);
        check(declarations);
      }
    },
  };
}
