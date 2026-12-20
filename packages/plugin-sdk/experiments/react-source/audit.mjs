import { sourceBindings } from './source-bindings.mjs';
import { authorDataKey } from './data-attributes.mjs';
import { projectedRotateTemplate } from './compile-attributes.mjs';
import ts from 'typescript';
import { validAnchor } from './boundary.mjs';
import { PLUGIN_ACCESSIBLE_ROLES } from '@netcatty/plugin-contract';
import { readFile } from 'node:fs/promises';
import { join, posix } from 'node:path';
import { previewChecks } from './styles-diagnostics.mjs';
import { collectDecorativeComponents, decorativeMarkup, mappedDecorativeMarkup, supportedState } from './audit-aria.mjs';
import { measurementChecks } from './audit-measurement.mjs';
import { importedBinding, styleScopes } from './audit-scope.mjs';
import { inlineDeclarations } from './styles-values.mjs';

const supportedImports = new Set([
  'registerHostReactView',
  'usePluginShortcuts',
  'useViewVisible',
  'useVisibleInterval',
  'VirtualWindow',
  'virtualRange',
  'PluginMetricChart',
  'PluginDataGrid',
  'PluginSplitPane',
  'PluginPopover',
  'PluginCodeEditor',
  'PluginBiChart',
  'PluginErCanvas',
  'DrawingSurface',
  'drawing',
  'linear',
  'localPoint',
  'ticks',
  'nearestX',
  'sampleLine',
  'zoomAt',
]);
const elements = new Set(
  'div section aside p nav article main header footer label strong small span b i em s del h1 h2 h3 button input textarea img select option optgroup form hr kbd code pre h4 ul li table thead tbody tfoot tr td th'.split(
    ' ',
  ),
);
const attributes = new Set(
  'key type className hidden title disabled placeholder onClick onChange onSubmit onKeyDown onKeyUp onContextMenu onDoubleClick onFocus onBlur onPointerDown onPointerMove onPointerUp onPointerCancel onMouseEnter onMouseLeave onWheel value readOnly checked rows alt src width height aria-label children'.split(
    ' ',
  ),
);

function resolveComponentId(checker, tag, file, fileSet) {
  if (!tag || !ts.isIdentifier(tag)) return;
  const declarations = checker.getSymbolAtLocation(tag)?.declarations;
  if (declarations?.length !== 1) return;
  const [decl] = declarations;
  if (ts.isFunctionDeclaration(decl) && decl.name && ts.isSourceFile(decl.parent)) {
    const isDefault = decl.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword);
    return file + '#' + (isDefault ? 'default' : decl.name.text);
  }
  let request, exported;
  if (ts.isImportSpecifier(decl)) {
    request = decl.parent.parent.parent.moduleSpecifier.text;
    exported = (decl.propertyName ?? decl.name).text;
  } else if (ts.isImportClause(decl)) {
    request = decl.parent.moduleSpecifier.text;
    exported = 'default';
  } else return;
  if (!request?.startsWith('./') && !request?.startsWith('../')) return;
  const base = posix.join(posix.dirname(file), request);
  const matches = [base, base + '.tsx', base + '.jsx', base + '.ts', base + '.js'].filter((p) => fileSet.has(p));
  if (matches.length === 1) return matches[0] + '#' + exported;
}

export async function auditSources(source, inputs, diagnostics, guarded = new Map(), classes) {
  const scopes = await styleScopes(source, inputs);
  const parsedFiles = [];
  for (const file of inputs) {
    if (
      !/\.[jt]sx?$/.test(file) ||
      file.includes('node_modules/') ||
      file.startsWith('../') ||
      file.includes(':')
    )
      continue;
    const src = ts.createSourceFile(
      file,
      await readFile(join(source, file), 'utf8'),
      ts.ScriptTarget.Latest,
      true,
    );
    parsedFiles.push({ file, src });
  }
  const fileSet = new Set(parsedFiles.map((entry) => entry.file));
  const decorativeComponents = collectDecorativeComponents(parsedFiles);
  for (const { file, src } of parsedFiles) {
    const compiled = guarded.get(file);
    const verified = compiled?.original === src.text ? compiled : undefined;
    function report(node, feature, details) {
      const { line, character } = src.getLineAndCharacterOfPosition(node.getStart());
      diagnostics.push({ file, line: line + 1, column: character + 1, feature, ...details });
    }
    const { getChecker, isGlobal } = sourceBindings(src);
    const ariaContext = {
      isDecorativeComponent(opening) {
        const id = resolveComponentId(getChecker(), opening.tagName, file, fileSet);
        return !!id && decorativeComponents.has(id);
      },
    };
    function isUndefined(node) {
      if (!ts.isIdentifier(node) || node.text !== 'undefined') return false;
      const checker = getChecker();
      const symbol = checker.getSymbolAtLocation(node);
      return !!symbol && checker.isUndefinedSymbol(symbol);
    }
    const measured = measurementChecks(src, getChecker, isGlobal);
    function visit(node) {
      classes?.inspect(node, getChecker);
      if (scopes && ts.isIdentifier(node) && /^[A-Z]/.test(node.text)) scopes.escaped(node, getChecker);
      if (ts.isImportDeclaration(node) && node.moduleSpecifier.text === '@netcatty/plugin-sdk/host-react') {
        const named = node.importClause?.namedBindings;
        if (named && ts.isNamedImports(named) && !node.importClause.isTypeOnly) {
          for (const spec of named.elements) {
            const name = (spec.propertyName ?? spec.name).text;
            if (!spec.isTypeOnly && !supportedImports.has(name)) report(spec, name);
          }
        }
      }
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        scopes?.child(node, getChecker);
        const tag = node.tagName.getText();
        if (/^[a-z]/.test(tag)) {
          if (!elements.has(tag)) report(node.tagName, '<' + tag + '>');
          const numeric =
            tag === 'input' &&
            node.attributes.properties.some((prop) => {
              if (!ts.isJsxAttribute(prop) || prop.name.getText() !== 'type') return false;
              const init = prop.initializer;
              const type = init && ts.isJsxExpression(init) ? init.expression : init;
              return type && ts.isStringLiteralLike(type) && type.text === 'number';
            });
          for (const prop of node.attributes.properties) {
            if (ts.isJsxSpreadAttribute(prop)) report(prop, 'spread props');
            else if (numeric && ['min', 'max', 'step', 'required'].includes(prop.name.getText())) continue;
            else if (tag === 'form' && prop.name.getText() === 'noValidate') continue;
            else if (tag === 'button' && prop.name.getText() === 'formNoValidate') continue;
            else if ((tag === 'input' || tag === 'textarea') && prop.name.getText() === 'maxLength') continue;
            else if (
              ['button', 'select', 'textarea', 'input'].includes(tag) &&
              prop.name.getText() === 'autoFocus'
            )
              continue;
            else if (['td', 'th'].includes(tag) && prop.name.getText() === 'colSpan') continue;
            else if (prop.name.getText() === 'data-plugin-chrome' &&
              ['div', 'main', 'section', 'article'].includes(tag) && prop.initializer &&
              ts.isStringLiteral(prop.initializer) && prop.initializer.text === 'full-bleed' &&
              node.attributes.properties.every(other => other === prop ||
                (ts.isJsxAttribute(other) && other.name.getText() !== 'data-plugin-chrome'))) continue;
            else if (authorDataKey(prop.name.getText()) !== undefined &&
              (!prop.initializer || ts.isStringLiteral(prop.initializer) ||
               (ts.isJsxExpression(prop.initializer) && prop.initializer.expression &&
                verified?.data?.get(prop.initializer.expression.getStart())?.key === prop.name.getText()))) continue;
            else if (prop.name.getText() === 'ref' && measured(prop)) continue;
            else if (supportedAccessibility(tag, prop, getChecker, ariaContext)) continue;
            else if (prop.name.getText() === 'aria-hidden' && validAriaHiddenValue(prop) &&
              mappedDecorativeMarkup(prop.parent.parent, ariaContext)) {
              report(prop, tag + '.aria-hidden', {
                layer: 'render',
                requested: 'aria-hidden',
                fallback: 'platform-default',
                reason: 'Mapped decorative subtree contains no static controls; runtime propagates aria-hidden to descendants.',
              });
            } else if (prop.name.getText() === 'style') {
              if (scopes && prop.getText().includes('var('))
                scopes.defer(prop, getChecker, (vars) => auditStyle(tag, prop, report, isUndefined, vars, verified));
              else auditStyle(tag, prop, report, isUndefined, [], verified);
            } else if (!attributes.has(prop.name.getText())) report(prop, tag + '.' + prop.name.getText());
          }
        }
      }
      if (
        ts.isIdentifier(node) &&
        ['document', 'window', 'navigator', 'getBoundingClientRect', 'setPointerCapture'].includes(node.text)
      ) {
        const global = ['window', 'document', 'navigator'].includes(node.text);
        if ((!global || (isGlobal(node) && !injectedCall(node))) && !measured(node)) report(node, node.text);
      }
      ts.forEachChild(node, visit);
    }
    visit(src);
  }
  scopes?.finish();
}

// Only evaluate finite choices of literal declarations. Conditions are opaque:
// both branches must work. Bound the cross product for dependent properties
// (e.g. two border sides or a local custom property and its consumer).
const maxVariants = 32;
function alternatives(expr, isUndefined) {
  const stack = [expr],
    values = [];
  while (stack.length) {
    let part = stack.pop();
    while (ts.isParenthesizedExpression(part)) part = part.expression;
    if (ts.isConditionalExpression(part)) {
      if (stack.length + values.length + 2 > maxVariants) return;
      stack.push(part.whenFalse, part.whenTrue);
    } else if (part.kind === ts.SyntaxKind.NullKeyword || isUndefined(part)) values.push(null);
    else values.push(part);
  }
  return values;
}

function literal(expr) {
  if (expr === null) return null;
  if (ts.isStringLiteralLike(expr)) return expr.text;
  let sign = 1;
  if (ts.isPrefixUnaryExpression(expr) && expr.operator === ts.SyntaxKind.MinusToken) {
    sign = -1;
    expr = expr.operand;
  }
  if (ts.isNumericLiteral(expr) && Number.isFinite(Number(expr.text))) return sign * Number(expr.text);
}

function auditStyle(tag, prop, report, isUndefined, variables, verified) {
  const attr = prop.initializer;
  const expr = attr && ts.isJsxExpression(attr) && attr.expression;
  const choices = expr && alternatives(expr, isUndefined);
  const feature = tag + '.style';
  if (!choices) return report(prop, feature);
  let remaining = maxVariants;
  for (const object of choices) {
    if (object === null) continue;
    if (!ts.isObjectLiteralExpression(object)) return report(prop, feature);
    let groups = [new Map()];
    let inherited = variables;
    for (const item of object.properties) {
      if (!ts.isPropertyAssignment(item) || !(ts.isIdentifier(item.name) || ts.isStringLiteral(item.name))) {
        inherited = []; // An unknown key could be a custom property.
        report(item, feature);
        continue;
      }
      const key = item.name.text;
      if (key.startsWith('--')) inherited = [];
      // Only the bundled copy at this exact source location has a runtime check.
      const offset = item.initializer.getStart();
      if (verified?.sites?.has(offset) || verified?.transforms?.has(offset)) continue;
      const values = alternatives(item.initializer, isUndefined)?.map(literal);
      if (!values || values.includes(undefined)) {
        if (key === 'transform' && (tag === 'div' || tag === 'span') && projectedRotateTemplate(item.initializer)) {
          report(item, feature + '.' + key, {
            layer: 'render',
            requested: 'rotate',
            fallback: 'platform-default',
            reason: 'Numeric translate+rotate template is projected for fixed-size solid fills and passive mono labels; arbitrary rotated subtrees remain unsupported.',
          });
        } else {
          report(item, feature + '.' + key);
        }
        continue;
      }
      if (groups.length * values.length > remaining) return report(prop, feature);
      groups = values.flatMap((value) => {
        const entries = new Map();
        inlineDeclarations({ [key]: value }, entries);
        return groups.map((group) => {
          const next = values.length === 1 ? group : new Map(group);
          for (const [name, raw] of entries) next.set(name, { raw, item });
          return next;
        });
      });
    }
    remaining -= groups.length;
    const reported = new Set();
    for (const entries of groups) {
      const group = Array.from(entries, ([name, { raw }]) => [name, raw]);
      const check = previewChecks([...inherited, ...group]);
      for (const [name, value] of group) {
        const { item } = entries.get(name);
        const control = name === 'accent-color' && tag === 'input' &&
          prop.parent.properties.every((p) => !ts.isJsxSpreadAttribute(p)) &&
          prop.parent.properties.some((p) => p.name.getText() === 'type' &&
            p.initializer && ts.isStringLiteral(p.initializer) && p.initializer.text === 'checkbox')
          ? 'checkbox' : tag;
        if (!reported.has(item) && !check(name, value, group, control)) {
          report(item, feature + '.' + name);
          reported.add(item);
        }
      }
    }
  }
}

// Matches only the view-scoped bindings supplied by window-bindings.mjs.
// A computed member, unknown event, or listener options still need review.
function injectedCall(node) {
  if (node.text === 'navigator') {
    const access = node.parent;
    if (
      !ts.isPropertyAccessExpression(access) ||
      access.expression !== node ||
      access.name.text !== 'clipboard' ||
      access.questionDotToken
    )
      return false;
    const method = access.parent;
    return (
      ts.isPropertyAccessExpression(method) &&
      !method.questionDotToken &&
      method.name.text === 'writeText' &&
      ts.isCallExpression(method.parent) &&
      method.parent.expression === method &&
      method.parent.arguments.length === 1
    );
  }
  if (node.text !== 'window') return false;
  const member = node.parent;
  if (!ts.isPropertyAccessExpression(member) || member.expression !== node || member.questionDotToken)
    return false;
  const call = member.parent;
  if (!ts.isCallExpression(call) || call.expression !== member || call.questionDotToken) return false;
  const method = member.name.text;
  if (['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'].includes(method)) return true;
  const [type] = call.arguments;
  return (
    ['addEventListener', 'removeEventListener'].includes(method) &&
    call.arguments.length === 2 &&
    ts.isStringLiteralLike(type) &&
    ['pointermove', 'pointerup', 'pointercancel', 'blur'].includes(type.text)
  );
}

// Recognize a negated class that cannot match React's compact id alphabet.
// Inspect the syntax without executing a regular expression from the plugin.
function preservesId(pattern) {
  if (!ts.isRegularExpressionLiteral(pattern)) return false;
  const match = /^\/\[\^((?:a-z|A-Z|0-9|_|\\w)+)-?\]\/g$/.exec(pattern.text);
  return !!match && (match[1].includes('\\w') ||
    ['a-z', 'A-Z', '0-9', '_'].every(range => match[1].includes(range)));
}

// Only the source renderer uses a compact prefix. Do not assume that
// unrelated hooks, mutable bindings or general string transforms are safe.
function reactAnchor(expr, checker) {
  if (ts.isIdentifier(expr)) {
    const declarations = checker.getSymbolAtLocation(expr)?.declarations;
    if (declarations?.length !== 1) return false;
    const [decl] = declarations;
    if (!ts.isVariableDeclaration(decl) || !(decl.parent.flags & ts.NodeFlags.Const)) return false;
    expr = decl.initializer;
  }
  if (!expr || !ts.isCallExpression(expr) || expr.questionDotToken) return false;
  if (ts.isPropertyAccessExpression(expr.expression) && expr.expression.name.text === 'replace') {
    const [pattern, replacement] = expr.arguments;
    if (expr.arguments.length !== 2 || !preservesId(pattern) ||
        !ts.isStringLiteralLike(replacement) || !/^[_-]?$/.test(replacement.text)) return false;
    expr = expr.expression.expression;
  }
  if (!ts.isCallExpression(expr) || expr.questionDotToken || expr.arguments.length ||
      !importedBinding(checker, expr.expression, 'react', 'useId')) return false;
  const [binding] = checker.getSymbolAtLocation(expr.expression).declarations;
  return ts.isImportSpecifier(binding) && !binding.isTypeOnly && !binding.parent.parent.isTypeOnly;
}

function validAriaHiddenValue(prop) {
  const attr = prop.initializer;
  const expression = attr && ts.isJsxExpression(attr) ? attr.expression : attr;
  if (!expression) return !attr;
  return ts.isStringLiteralLike(expression)
    ? ['true', 'false'].includes(expression.text)
    : [ts.SyntaxKind.TrueKeyword, ts.SyntaxKind.FalseKeyword].includes(expression.kind);
}

function supportedAccessibility(tag, prop, getChecker, ariaContext) {
  const name = prop.name.getText();
  const attr = prop.initializer;
  const expression = attr && ts.isJsxExpression(attr) ? attr.expression : attr;
  if (tag === 'button' && name === 'id')
    return expression && (ts.isStringLiteralLike(expression)
      ? validAnchor(expression.text)
      : reactAnchor(expression, getChecker()));
  if (name === 'tabIndex' && ['div', 'span', 'section', 'button', 'input', 'select', 'textarea'].includes(tag)) {
    const index = expression && literal(expression);
    return Number.isInteger(index) && index >= -1 && index <= 32767;
  }
  if (name === 'aria-hidden' && decorativeMarkup(prop.parent.parent, 0, ariaContext)) {
    return validAriaHiddenValue(prop);
  }
  if (name === 'role') {
    return (
      expression && ts.isStringLiteralLike(expression) && PLUGIN_ACCESSIBLE_ROLES.includes(expression.text)
    );
  }
  return supportedState(tag, name, prop, expression, getChecker);
}
