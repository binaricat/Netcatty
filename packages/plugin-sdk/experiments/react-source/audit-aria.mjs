import ts from 'typescript';
import { importedBinding } from './audit-scope.mjs';

const comparisons = new Set(['===', '!==', '==', '!=', '<', '>', '<=', '>=']);

// Prove values, never assume a binding is boolean from its type/name.
// State is checked separately so aliases and setters cannot recurse.
function booleanValue(node, getChecker, depth = 0) {
  if (!node || depth > 8) return false;
  if (ts.isParenthesizedExpression(node)) return booleanValue(node.expression, getChecker, depth + 1);
  if ([ts.SyntaxKind.TrueKeyword, ts.SyntaxKind.FalseKeyword].includes(node.kind)) return true;
  if (ts.isBinaryExpression(node)) return comparisons.has(node.operatorToken.getText());
  if (ts.isPrefixUnaryExpression(node)) return node.operator === ts.SyntaxKind.ExclamationToken;
  if (ts.isCallExpression(node)) {
    const fn = node.expression;
    return ts.isIdentifier(fn) && fn.text === 'Boolean' && !getChecker().getSymbolAtLocation(fn);
  }
  if (!ts.isIdentifier(node)) return false;
  const decl = getChecker().getSymbolAtLocation(node)?.valueDeclaration;
  return (
    !!decl &&
    ts.isVariableDeclaration(decl) &&
    ts.isIdentifier(decl.name) &&
    !!(decl.parent.flags & ts.NodeFlags.Const) &&
    booleanValue(decl.initializer, getChecker, depth + 1)
  );
}

function booleanState(node, getChecker) {
  if (!ts.isIdentifier(node)) return false;
  const checker = getChecker();
  const field = checker.getSymbolAtLocation(node)?.valueDeclaration;
  if (!field || !ts.isBindingElement(field) || !ts.isArrayBindingPattern(field.parent)) return false;
  const decl = field.parent.parent;
  const [first, second] = field.parent.elements;
  if (
    !ts.isVariableDeclaration(decl) ||
    !(decl.parent.flags & ts.NodeFlags.Const) ||
    field.parent.elements.length !== 2 ||
    first !== field ||
    field.dotDotDotToken ||
    field.initializer ||
    !second ||
    !ts.isBindingElement(second) ||
    second.dotDotDotToken ||
    second.initializer ||
    !ts.isIdentifier(second.name)
  )
    return false;
  const call = decl.initializer;
  if (
    !call ||
    !ts.isCallExpression(call) ||
    call.arguments.length !== 1 ||
    !importedBinding(checker, call.expression, 'react', 'useState') ||
    !booleanValue(call.arguments[0], getChecker)
  )
    return false;
  const setter = checker.getSymbolAtLocation(second.name);
  if (!setter) return false;
  // Follow calls only within the lexical scope of this state. Passing a
  // setter as a callback, assigning an alias or packing it in an object
  // makes future values opaque. Reject those, including shorthand exports.
  function unknown(n) {
    if (ts.isIdentifier(n) && n !== second.name && n.text === second.name.text) {
      const parent = n.parent;
      const symbol = ts.isShorthandPropertyAssignment(parent)
        ? checker.getShorthandAssignmentValueSymbol(parent)
        : checker.getSymbolAtLocation(n);
      if (symbol === setter) {
        if (!ts.isCallExpression(parent) || parent.expression !== n || parent.arguments.length !== 1)
          return true;
        const arg = parent.arguments[0];
        if (ts.isArrowFunction(arg)) return !!arg.modifiers?.length || !booleanValue(arg.body, getChecker);
        return !booleanValue(arg, getChecker);
      }
    }
    return ts.forEachChild(n, unknown);
  }
  const statement = decl.parent.parent;
  return (
    ts.isVariableStatement(statement) &&
    !statement.modifiers?.length &&
    ts.isBlock(statement.parent) &&
    !unknown(statement.parent)
  );
}

function literalRole(prop, allowed) {
  const attrs = prop.parent.properties;
  if (attrs.some(ts.isJsxSpreadAttribute)) return false;
  const roles = attrs.filter((a) => a.name.getText() === 'role');
  if (roles.length !== 1) return false;
  const init = roles[0].initializer;
  const role = init && ts.isJsxExpression(init) ? init.expression : init;
  return !!role && ts.isStringLiteralLike(role) && allowed.includes(role.text);
}

export function supportedState(tag, name, prop, expression, getChecker) {
  if (name === 'aria-live') {
    return ['div', 'span', 'p', 'section'].includes(tag) && literalRole(prop, ['status']) &&
      prop.parent.properties.filter(a => a.name.getText() === name).length === 1 &&
      !!expression && ts.isStringLiteralLike(expression) && expression.text === 'polite';
  }
  if (name === 'aria-haspopup') {
    // Only a native button carries this property. Do not silence a dynamic
    // token, an overridden declaration, or a non-button with a button role.
    if (
      tag !== 'button' ||
      prop.parent.properties.some(ts.isJsxSpreadAttribute) ||
      prop.parent.properties.filter((a) => a.name.getText() === name).length !== 1
    )
      return false;
    if (expression && ts.isStringLiteralLike(expression))
      return ['true', 'false', 'menu', 'listbox', 'tree', 'grid', 'dialog'].includes(expression.text);
  } else if (name === 'aria-modal') {
    if (!['section', 'div', 'aside', 'main', 'article'].includes(tag) || !literalRole(prop, ['dialog', 'alertdialog'])) return false;
  } else if (!['aria-selected', 'aria-expanded', 'aria-pressed'].includes(name)) return false;
  if (!expression) return !prop.initializer;
  if (ts.isStringLiteralLike(expression))
    return (
      ['true', 'false'].includes(expression.text) || (name === 'aria-pressed' && expression.text === 'mixed')
    );
  return booleanValue(expression, getChecker) || booleanState(expression, getChecker);
}

const decorativeTags = new Set(['span', 'div', 'img', 'i', 'b', 'em', 'strong', 'small']);
const reservedItemProps = new Set(['children', 'element', 'node', 'component', 'jsx']);

function isFragmentTag(name) {
  return name === 'Fragment' || name === 'React.Fragment';
}

function hasUnsafeDecorativeAttrs(attrs) {
  return attrs.properties.some(
    (a) => ts.isJsxSpreadAttribute(a) || /^(?:on[A-Z]|tabIndex$|children$|ref$)/.test(a.name.getText()),
  );
}

// Only certify decorative markup whose descendants cannot add native
// controls. A component, mapped subtree or spread still needs review,
// unless the component itself is proven decorative in the audited sources.
export function decorativeMarkup(node, depth = 0, context) {
  if (depth > 32 || !node) return false;
  if (ts.isJsxFragment(node)) {
    return node.children.every(
      (child) =>
        ts.isJsxText(child) ||
        decorativeMarkup(ts.isJsxElement(child) ? child.openingElement : child, depth + 1, context),
    );
  }
  if (!(ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node))) return false;
  const tag = node.tagName.getText();
  if (isFragmentTag(tag)) {
    if (node.attributes.properties.some((a) => ts.isJsxSpreadAttribute(a) || a.name.getText() !== 'key'))
      return false;
    if (ts.isJsxSelfClosingElement(node)) return true;
    return node.parent.children.every(
      (child) =>
        ts.isJsxText(child) ||
        decorativeMarkup(ts.isJsxElement(child) ? child.openingElement : child, depth + 1, context),
    );
  }
  if (hasUnsafeDecorativeAttrs(node.attributes)) return false;
  if (!decorativeTags.has(tag)) {
    if (!/^[A-Z]/.test(tag) || !context?.isDecorativeComponent?.(node)) return false;
    if (ts.isJsxSelfClosingElement(node)) return true;
    return node.parent.children.every((child) => ts.isJsxText(child) && !child.text.trim());
  }
  if (ts.isJsxSelfClosingElement(node)) return true;
  return node.parent.children.every(
    (child) =>
      ts.isJsxText(child) ||
      decorativeMarkup(ts.isJsxElement(child) ? child.openingElement : child, depth + 1, context),
  );
}

export function collectDecorativeComponents(parsedFiles) {
  const result = new Set();
  for (const { file, src } of parsedFiles) {
    for (const stmt of src.statements) {
      if (!ts.isFunctionDeclaration(stmt) || !stmt.name || !stmt.body) continue;
      if (stmt.asteriskToken || stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.AsyncKeyword)) continue;
      let returns = 0;
      let safe = true;
      function scan(node) {
        if (!safe) return;
        if (ts.isFunctionLike(node) && node !== stmt) return;
        if (ts.isReturnStatement(node)) {
          returns++;
          let expr = node.expression;
          while (expr && ts.isParenthesizedExpression(expr)) expr = expr.expression;
          if (!expr || expr.kind === ts.SyntaxKind.NullKeyword ||
              (ts.isIdentifier(expr) && expr.text === 'undefined')) return;
          const target = ts.isJsxElement(expr) ? expr.openingElement : expr;
          if (!decorativeMarkup(target)) safe = false;
          return;
        }
        ts.forEachChild(node, scan);
      }
      scan(stmt.body);
      if (returns > 0 && safe) {
        const isDefault = stmt.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword);
        result.add(file + '#' + (isDefault ? 'default' : stmt.name.text));
      }
    }
  }
  return result;
}

function isSimpleMappedText(expr, paramName) {
  if (!expr) return false;
  while (ts.isParenthesizedExpression(expr)) expr = expr.expression;
  if (ts.isStringLiteralLike(expr) || ts.isNumericLiteral(expr)) return true;
  if (ts.isPropertyAccessExpression(expr) && !expr.questionDotToken &&
      ts.isIdentifier(expr.expression) && expr.expression.text === paramName &&
      !reservedItemProps.has(expr.name.text)) {
    return true;
  }
  return false;
}

function isMappedDecorativeExpr(expr, paramName, depth, context) {
  if (!expr || depth > 32) return false;
  while (ts.isParenthesizedExpression(expr)) expr = expr.expression;
  if (expr.kind === ts.SyntaxKind.NullKeyword || (ts.isIdentifier(expr) && expr.text === 'undefined'))
    return true;
  if (ts.isBinaryExpression(expr) && expr.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken)
    return isMappedDecorativeExpr(expr.right, paramName, depth + 1, context);
  if (ts.isConditionalExpression(expr)) {
    return (
      isMappedDecorativeExpr(expr.whenTrue, paramName, depth + 1, context) &&
      isMappedDecorativeExpr(expr.whenFalse, paramName, depth + 1, context)
    );
  }
  if (ts.isJsxFragment(expr)) {
    return expr.children.every((child) => isMappedDecorativeChild(child, paramName, depth + 1, context));
  }
  if (ts.isJsxSelfClosingElement(expr) || ts.isJsxElement(expr)) {
    const opening = ts.isJsxElement(expr) ? expr.openingElement : expr;
    const tag = opening.tagName.getText();
    if (isFragmentTag(tag)) {
      if (opening.attributes.properties.some((a) => ts.isJsxSpreadAttribute(a) || a.name.getText() !== 'key'))
        return false;
      if (ts.isJsxSelfClosingElement(expr)) return true;
      return expr.children.every((child) => isMappedDecorativeChild(child, paramName, depth + 1, context));
    }
    if (hasUnsafeDecorativeAttrs(opening.attributes)) return false;
    if (!decorativeTags.has(tag)) {
      if (!/^[A-Z]/.test(tag) || !context?.isDecorativeComponent?.(opening)) return false;
      if (ts.isJsxSelfClosingElement(expr)) return true;
      return expr.children.every((child) => ts.isJsxText(child) && !child.text.trim());
    }
    if (ts.isJsxSelfClosingElement(expr)) return true;
    return expr.children.every((child) => isMappedDecorativeChild(child, paramName, depth + 1, context));
  }
  return false;
}

function isMappedDecorativeChild(child, paramName, depth, context) {
  if (ts.isJsxText(child)) return true;
  if (ts.isJsxExpression(child)) {
    if (!child.expression) return true;
    return (
      isSimpleMappedText(child.expression, paramName) ||
      isMappedDecorativeExpr(child.expression, paramName, depth + 1, context)
    );
  }
  return isMappedDecorativeExpr(child, paramName, depth + 1, context);
}

// Verify a decorative container whose children include a `.map(...)` producing
// only decorative JSX without native controls, handlers, or unknown components.
export function mappedDecorativeMarkup(node, context) {
  if (!ts.isJsxOpeningElement(node)) return false;
  const tag = node.tagName.getText();
  if (!decorativeTags.has(tag) || hasUnsafeDecorativeAttrs(node.attributes)) return false;
  let sawMap = false;
  for (const child of node.parent.children) {
    if (ts.isJsxText(child)) continue;
    if (ts.isJsxElement(child) || ts.isJsxSelfClosingElement(child) || ts.isJsxFragment(child)) {
      const target = ts.isJsxElement(child) ? child.openingElement : child;
      if (!decorativeMarkup(target, 1, context)) return false;
      continue;
    }
    if (!ts.isJsxExpression(child) || !child.expression) return false;
    const call = child.expression;
    if (
      !ts.isCallExpression(call) ||
      !ts.isPropertyAccessExpression(call.expression) ||
      call.expression.name.text !== 'map' ||
      call.arguments.length < 1
    )
      return false;
    const cb = call.arguments[0];
    if (!ts.isArrowFunction(cb) && !ts.isFunctionExpression(cb)) return false;
    const firstParam = cb.parameters[0];
    if (!firstParam || !ts.isIdentifier(firstParam.name)) return false;
    const paramName = firstParam.name.text;
    sawMap = true;
    if (!ts.isBlock(cb.body)) {
      if (!isMappedDecorativeExpr(cb.body, paramName, 1, context)) return false;
      continue;
    }
    let returns = 0;
    let safe = true;
    function scan(n) {
      if (!safe) return;
      if (ts.isFunctionLike(n) && n !== cb) return;
      if (ts.isReturnStatement(n)) {
        returns++;
        if (!isMappedDecorativeExpr(n.expression, paramName, 1, context)) safe = false;
        return;
      }
      ts.forEachChild(n, scan);
    }
    scan(cb.body);
    if (!returns || !safe) return false;
  }
  return sawMap;
}
