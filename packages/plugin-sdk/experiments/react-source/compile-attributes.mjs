import ts from 'typescript';
import { supportsTransform } from './transforms.mjs';
import semver from 'semver';
import { measurementChecks } from './audit-measurement.mjs';
import { sourceBindings } from './source-bindings.mjs';
import { authorDataKey } from './data-attributes.mjs';

function numericExpression(expr, depth = 0) {
  if (depth > 16) return false;
  const child = (e) => numericExpression(e, depth + 1);
  if (ts.isParenthesizedExpression(expr)) return child(expr.expression);
  if (ts.isConditionalExpression(expr)) return child(expr.whenTrue) && child(expr.whenFalse);
  if (ts.isBinaryExpression(expr))
    return (
      ['+', '-', '*', '/', '??'].includes(expr.operatorToken.getText()) &&
      child(expr.left) &&
      child(expr.right)
    );
  if (ts.isCallExpression(expr)) {
    if (/^Math\.(min|max)$/.test(expr.expression.getText()))
      return expr.arguments.length === 2 && expr.arguments.every(child);
    return (
      /^Math\.(round|ceil|floor)$/.test(expr.expression.getText()) &&
      expr.arguments.length === 1 &&
      child(expr.arguments[0])
    );
  }
  if (ts.isPropertyAccessExpression(expr)) return child(expr.expression);
  return ts.isIdentifier(expr) || ts.isNumericLiteral(expr);
}

// Account for translation and uniform scale only. Rotation depends on
// the painted geometry, even when its angle is known. Each slot must be
// a whole number token with a fixed unit, never a function or CSS fragment.
function transformTemplate(value) {
  if (value.templateSpans.length > 32 || value.end - value.pos > 4096) return false;
  let sample = value.head.text;
  for (const { expression, literal } of value.templateSpans) {
    if (!numericExpression(expression)) return false;
    if (/scale\(\s*$/i.test(sample)) {
      if (!/^\s*\)/.test(literal.text)) return false;
    } else if (!/(?:translate[xy]?\(|,)\s*$/i.test(sample) ||
               !/^(?:px|%)\s*[,)]/i.test(literal.text)) return false;
    sample += '1' + literal.text;
  }
  return !/rotate\(/i.test(sample) && supportsTransform('transform', sample);
}

// Recognize numeric translate + rotate templates used by projected solid fills
// and rotated passive labels. Keep standalone rotate(...) and arbitrary units blocking.
export function projectedRotateTemplate(value) {
  if (!ts.isTemplateExpression(value) || value.templateSpans.length > 32 || value.end - value.pos > 4096)
    return false;
  let sample = value.head.text;
  for (const { expression, literal } of value.templateSpans) {
    if (!numericExpression(expression)) return false;
    if (/scale\(\s*$/i.test(sample)) {
      if (!/^\s*\)/.test(literal.text)) return false;
    } else if (/rotate\(\s*$/i.test(sample)) {
      if (!/^(?:deg|turn|grad|rad)\s*\)/i.test(literal.text)) return false;
    } else if (!/(?:translate[xy]?\(|,)\s*$/i.test(sample) ||
               !/^(?:px|%)\s*[,)]/i.test(literal.text)) return false;
    sample += '1' + literal.text;
  }
  return /translate[xy]?\(/i.test(sample) && /rotate\(/i.test(sample) && supportsTransform('transform', sample);
}

// Check intrinsic JSX with fixed-unit lengths and local data attributes.
// Keep the source untouched for diagnostics and leave component props,
// selectors, computed keys and arbitrary CSS strings on the normal audit path.
export function guardAttributes(file, original, api) {
  const isolated = original.includes('getComputedStyle') && typeof api === 'string' &&
    semver.validRange(api) && semver.subset(api, '>=0.1.0-0 <0.2.0', { includePrerelease: true });
  if (!isolated && !original.includes('${') && !original.includes('data-')) return;
  const src = ts.createSourceFile(file, original, ts.ScriptTarget.Latest, true);
  if (src.parseDiagnostics.length) return;
  const sites = new Map();
  const transforms = new Map();
  const data = new Map();
  const names = new Set();
  function inspectData(node) {
    const key = node.name.getText();
    if (authorDataKey(key) === undefined || !node.initializer || !ts.isJsxExpression(node.initializer)) return;
    const tag = node.parent.parent.tagName;
    const expr = node.initializer.expression;
    if (!ts.isIdentifier(tag) || !/^[a-z]/.test(tag.text) || !expr ||
        !(ts.isCallExpression(expr) || ts.isIdentifier(expr) || ts.isPropertyAccessExpression(expr))) return;
    const offset = expr.getStart();
    const { line, character } = src.getLineAndCharacterOfPosition(offset);
    data.set(offset, { file, line: line + 1, column: character + 1, key, end: expr.end });
  }
  function inspect(item) {
    if (!ts.isIdentifier(item.name) && !ts.isStringLiteral(item.name)) return;
    const key = item.name.text;
    const value = item.initializer;
    if (!ts.isTemplateExpression(value)) return;
    if (key === 'transform' && transformTemplate(value)) {
      const offset = value.getStart();
      const { line, character } = src.getLineAndCharacterOfPosition(offset);
      transforms.set(offset, { file, line: line + 1, column: character + 1, key });
      return;
    }
    if (value.head.text || value.templateSpans.length !== 1) return;
    const { expression, literal } = value.templateSpans[0];
    const unit = literal.text;
    if (unit !== 'px' && unit !== '%') return;
    if (
      !/^(width|height|(min|max)(Width|Height))$/.test(key) &&
      !(unit === 'px' && /^padding(Left|Right|Top|Bottom)$/.test(key))
    )
      return;
    if (ts.isNumericLiteral(expression) || !numericExpression(expression)) return;
    const offset = value.getStart();
    const { line, character } = src.getLineAndCharacterOfPosition(offset);
    sites.set(offset, { file, line: line + 1, column: character + 1, key, unit });
  }
  function visit(node) {
    if (ts.isIdentifier(node)) names.add(node.text);
    if (ts.isJsxAttribute(node) && node.name.getText().startsWith('data-')) inspectData(node);
    if (ts.isJsxAttribute(node) && node.name.getText() === 'style') {
      const tag = node.parent.parent.tagName;
      const obj = node.initializer && ts.isJsxExpression(node.initializer) && node.initializer.expression;
      if (ts.isIdentifier(tag) && /^[a-z]/.test(tag.text) && obj && ts.isObjectLiteralExpression(obj))
        for (const item of obj.properties) if (ts.isPropertyAssignment(item)) inspect(item);
    }
    ts.forEachChild(node, visit);
  }
  visit(src);
  const staticChecks = [];
  const edits = [];
  if (isolated) {
    // In V1 a stylesheet was applied only in the display host. On a
    // plain intrinsic ref without inline style the isolated document
    // reported static positioning. Keep the author's own early return
    // only where the ref, global names and entire guard were verified.
    const { getChecker, isGlobal } = sourceBindings(src);
    const check = measurementChecks(src, getChecker, isGlobal, (guard, exit) => {
      const start = guard.getStart();
      const { line, character } = src.getLineAndCharacterOfPosition(start);
      staticChecks.push({ file, line: line + 1, column: character + 1 });
      edits.push([start, '{ ' + exit.getText() + ' }', guard.end]);
    });
    check(src);
  }
  if (!sites.size && !transforms.size && !data.size && !edits.length) return;
  const unique = initial => {
    let name = initial;
    while (names.has(name)) name += '_';
    return name;
  };
  // Collect edits against the original file. A callback in a data attribute
  // can itself contain JSX, so guard expressions without replacing their bodies.
  const imports = [];
  if (sites.size) {
    const name = unique('__ncCheckedLength');
    for (const offset of sites.keys()) edits.push([offset, name]);
    imports.push('import { checkedLength as ' + name + " } from 'source-probe/checked-length';");
  }
  if (transforms.size) {
    const name = unique('__ncCheckedTransform');
    for (const offset of transforms.keys()) edits.push([offset, name]);
    imports.push('import { checkedTransform as ' + name + " } from 'source-probe/checked-transform';");
  }
  if (data.size) {
    const name = unique('__ncCheckedData');
    for (const [offset, { end }] of data) edits.push([offset, name + '('], [end, ')']);
    imports.push('import { checkedData as ' + name + " } from 'source-probe/data-attributes';");
  }
  const parts = [];
  let last = 0;
  for (const [offset, text, end = offset] of edits.sort(([a], [b]) => a - b)) {
    parts.push(original.slice(last, offset), text);
    last = end;
  }
  parts.push(original.slice(last), '\n', imports.join('\n'), '\n');
  return { contents: parts.join(''), sites, transforms, data, staticChecks };
}
