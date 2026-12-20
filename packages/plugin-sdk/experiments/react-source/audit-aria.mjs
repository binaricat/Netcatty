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

// Only certify decorative markup whose descendants cannot add native
// controls. A component, mapped subtree or spread still needs review.
export function decorativeMarkup(node, depth = 0) {
  if (depth > 32 || !(ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node))) return false;
  if (!['span', 'div', 'img', 'i', 'b', 'em', 'strong', 'small'].includes(node.tagName.getText())) return false;
  if (node.attributes.properties.some(a => ts.isJsxSpreadAttribute(a) ||
      /^(?:on[A-Z]|tabIndex$|children$|ref$)/.test(a.name.getText()))) return false;
  if (ts.isJsxSelfClosingElement(node)) return true;
  return node.parent.children.every(child => ts.isJsxText(child) ||
    decorativeMarkup(ts.isJsxElement(child) ? child.openingElement : child, depth + 1));
}
