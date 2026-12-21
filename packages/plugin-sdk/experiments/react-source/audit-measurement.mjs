// Build-time checks only. Resolve actual React refs and event parameters,
// not names or author type annotations. Keep unknown uses in the review list.
import ts from 'typescript';
import { importedBinding } from './audit-scope.mjs';

const coordinates = new Set(['x', 'y', 'width', 'height', 'left', 'top', 'right', 'bottom']);
const boxes = new Set(['div', 'section', 'aside', 'article', 'main', 'header', 'footer', 'nav', 'button']);

function binding(value) {
  const d = value.parent;
  if (
    ts.isVariableDeclaration(d) &&
    d.initializer === value &&
    ts.isIdentifier(d.name) &&
    d.parent.flags & ts.NodeFlags.Const &&
    !ts.getCombinedModifierFlags(d)
  )
    return d.name;
}

function member(expr, name) {
  if (expr && ts.isPropertyAccessExpression(expr) && !expr.questionDotToken && expr.name.text === name)
    return expr.expression;
}

function method(receiver, name) {
  const access = receiver.parent;
  const call = access.parent;
  if (
    member(access, name) === receiver &&
    ts.isCallExpression(call) &&
    !call.questionDotToken &&
    call.expression === access
  )
    return call;
}

function attr(expr, name) {
  const jsx = expr.parent;
  if (!ts.isJsxExpression(jsx) || !ts.isJsxAttribute(jsx.parent) || jsx.parent.name.getText() !== name)
    return;
  const list = jsx.parent.parent;
  if (
    list.properties.some(ts.isJsxSpreadAttribute) ||
    list.properties.filter((p) => p.name.getText() === name).length !== 1
  )
    return;
  return list.parent;
}

function wheel(el) {
  const add = method(el, 'addEventListener');
  const call = add || method(el, 'removeEventListener');
  if (!call) return false;
  const [type, fn, options] = call.arguments;
  if (!type || !ts.isStringLiteral(type) || type.text !== 'wheel' || !fn || !ts.isIdentifier(fn))
    return false;
  if (call.arguments.length === 2) return true;
  if (
    !add ||
    call.arguments.length !== 3 ||
    !ts.isObjectLiteralExpression(options) ||
    options.properties.length !== 1
  )
    return false;
  const p = options.properties[0];
  return (
    ts.isPropertyAssignment(p) &&
    p.name.text === 'passive' &&
    p.initializer.kind === ts.SyntaxKind.FalseKeyword
  );
}

function single(body) {
  return ts.isBlock(body) && body.statements.length === 1 ? body.statements[0] : body;
}

function comparison(expr, op, value) {
  if (
    ts.isBinaryExpression(expr) &&
    expr.operatorToken.kind === op &&
    ts.isStringLiteral(expr.right) &&
    expr.right.text === value
  )
    return expr.left;
}

// Recognize only an optional style guard and a measurement of the same
// attached ref. No window or browser service is injected.
function optionalStyleCheck(el, isGlobal) {
  const call = el.parent;
  if (!ts.isCallExpression(call) || call.arguments.length !== 1 || call.arguments[0] !== el) return;
  const win = member(call.expression, 'getComputedStyle');
  const access = call.parent;
  if (!win || win.getText() !== 'window' || !isGlobal(win) || member(access, 'position') !== call) return;
  const inner = access.parent.parent;
  if (
    !ts.isIfStatement(inner) ||
    inner.elseStatement ||
    comparison(inner.expression, ts.SyntaxKind.EqualsEqualsEqualsToken, 'static') !== access
  )
    return;
  const exit = single(inner.thenStatement);
  if (!ts.isReturnStatement(exit) || exit.expression?.kind !== ts.SyntaxKind.NullKeyword) return;
  const guard = ts.isBlock(inner.parent) ? inner.parent.parent : inner.parent;
  if (
    !ts.isIfStatement(guard) ||
    guard.elseStatement ||
    single(guard.thenStatement) !== inner ||
    !ts.isBlock(guard.parent)
  )
    return;
  const { expression: condition } = guard;
  if (
    !ts.isBinaryExpression(condition) ||
    condition.operatorToken.kind !== ts.SyntaxKind.AmpersandAmpersandToken
  )
    return;
  const first = comparison(condition.left, ts.SyntaxKind.ExclamationEqualsEqualsToken, 'undefined');
  const second = comparison(condition.right, ts.SyntaxKind.EqualsEqualsEqualsToken, 'function');
  if (!first || !second || !ts.isTypeOfExpression(first) || !ts.isTypeOfExpression(second)) return;
  const globals = [first.expression, member(second.expression, 'getComputedStyle'), win];
  if (!globals.every((n) => n && ts.isIdentifier(n) && n.text === 'window' && isGlobal(n))) return;
  const statements = guard.parent.statements;
  const next = statements[statements.indexOf(guard) + 1];
  if (next && ts.isVariableStatement(next)) return { globals, next, guard, exit };
}

function measuredRef(value, checker, uses, isGlobal, rect) {
  const init = value.parent.initializer;
  if (
    !init ||
    !ts.isCallExpression(init) ||
    binding(init) !== value ||
    !importedBinding(checker, init.expression, 'react', 'useRef') ||
    init.arguments.length !== 1 ||
    init.arguments[0].kind !== ts.SyntaxKind.NullKeyword
  )
    return;
  let attachment;
  const accepted = [];
  const fallbacks = [];
  for (const id of uses(value)) {
    const tag = attr(id, 'ref');
    if (tag) {
      if (attachment || !boxes.has(tag.tagName.getText())) return;
      attachment = id.parent.parent;
      continue;
    }
    if (member(id.parent, 'current') !== id) return;
    const alias = binding(id.parent);
    if (!alias) return;
    const declaration = alias.parent.parent.parent;
    if (
      !ts.isVariableStatement(declaration) ||
      !ts.isBlock(declaration.parent) ||
      declaration.declarationList.declarations.length !== 1
    )
      return;
    const statements = declaration.parent.statements;
    const guard = statements[statements.indexOf(declaration) + 1];
    if (
      !guard ||
      !ts.isIfStatement(guard) ||
      guard.elseStatement ||
      !ts.isPrefixUnaryExpression(guard.expression) ||
      guard.expression.operator !== ts.SyntaxKind.ExclamationToken ||
      !ts.isReturnStatement(single(guard.thenStatement))
    )
      return;
    const reads = uses(alias);
    if (reads[0] !== guard.expression.operand) return;
    const checks = [],
      measured = [];
    for (const el of reads.slice(1)) {
      if (wheel(el)) continue;
      const check = optionalStyleCheck(el, isGlobal);
      if (check) {
        checks.push(check);
        continue;
      }
      const call = method(el, 'getBoundingClientRect');
      if (!call || !rect(call)) return;
      measured.push(call);
      accepted.push(call.expression.name);
    }
    for (const { globals, next, guard, exit } of checks) {
      if (!measured.some((call) => call.parent.parent.parent === next)) return;
      accepted.push(...globals);
      fallbacks.push({ guard, exit });
    }
  }
  if (!attachment || !accepted.length) return;
  const inline = attachment.parent.properties.some((p) => p.name?.getText() === 'style');
  return { nodes: [attachment, ...accepted], fallbacks: inline ? [] : fallbacks };
}

// Accept a direct synchronous JSX handler or a local immutable handler,
// optionally forwarded the same first argument by an inline wrapper.
function eventSource(param, uses) {
  const fn = param.parent;
  if (
    !ts.isArrowFunction(fn) ||
    fn.parameters[0] !== param ||
    fn.modifiers?.length ||
    param.dotDotDotToken ||
    param.initializer
  )
    return;
  for (const id of uses(param.name)) {
    if (
      !ts.isPropertyAccessExpression(id.parent) ||
      id.parent.expression !== id ||
      ts.isAssignmentTarget(id.parent) ||
      ts.isDeleteExpression(id.parent.parent)
    )
      return;
  }
  if (ts.isJsxExpression(fn.parent)) return fn;
  const name = binding(fn);
  if (!name) return;
  const references = uses(name);
  if (references.length !== 1) return;
  const [id] = references;
  if (ts.isJsxExpression(id.parent)) return id;
  const call = id.parent,
    wrapper = call.parent;
  if (
    !ts.isCallExpression(call) ||
    call.expression !== id ||
    !ts.isArrowFunction(wrapper) ||
    wrapper.body !== call ||
    wrapper.modifiers?.length
  )
    return;
  const forwarded = wrapper.parameters[0]?.name;
  if (
    forwarded &&
    ts.isIdentifier(forwarded) &&
    !wrapper.parameters[0].dotDotDotToken &&
    uses(forwarded)[0] === call.arguments[0]
  )
    return wrapper;
}

function routedGesture(tag) {
  // Only synchronous JSX nesting with known event propagation. Do not
  // follow unknown components, portals, or a saved subtree.
  for (let n = tag; n; n = n.parent) {
    if (ts.isJsxElement(n) || ts.isJsxSelfClosingElement(n)) {
      const el = ts.isJsxElement(n) ? n.openingElement : n;
      if (!boxes.has(el.tagName.getText())) return false;
      const props = el.attributes.properties;
      if (props.some(ts.isJsxSpreadAttribute)) return false;
      if (
        ['onPointerMove', 'onPointerUp', 'onPointerCancel'].every((event) => {
          const matches = props.filter((p) => p.name.getText() === event);
          const value = matches[0]?.initializer?.expression;
          return matches.length === 1 && value && ts.isArrowFunction(value);
        })
      )
        return true;
    }
    if (
      ts.isArrowFunction(n) &&
      ts.isCallExpression(n.parent) &&
      member(n.parent.expression, 'map') &&
      n.parent.arguments[0] === n
    )
      continue;
    if (
      ts.isFunctionLike(n) ||
      ts.isJsxAttribute(n) ||
      ts.isVariableDeclaration(n) ||
      (ts.isCallExpression(n) && !member(n.expression, 'map'))
    )
      return false;
  }
  return false;
}

function eventMethod(call, checker, uses, rect) {
  const receiver = member(call.expression.expression, 'currentTarget');
  if (!receiver || !ts.isIdentifier(receiver) || call.questionDotToken || call.expression.questionDotToken)
    return;
  const declarations = checker.getSymbolAtLocation(receiver)?.declarations;
  const param = declarations?.[0];
  if (
    declarations?.length !== 1 ||
    !ts.isParameter(param) ||
    !ts.isIdentifier(param.name) ||
    ts.findAncestor(receiver, ts.isFunctionLike) !== param.parent
  )
    return;
  const handler = eventSource(param, uses);
  if (!handler) return;
  if (call.expression.name.text === 'getBoundingClientRect') {
    return attr(handler, 'onClick')?.tagName.getText() === 'button' && rect(call);
  }
  const pointer = member(call.arguments[0], 'pointerId');
  if (
    !pointer ||
    !ts.isIdentifier(pointer) ||
    call.arguments.length !== 1 ||
    checker.getSymbolAtLocation(pointer) !== checker.getSymbolAtLocation(receiver)
  )
    return;
  const tag = attr(handler, 'onPointerDown');
  return tag && routedGesture(tag);
}

export function measurementChecks(src, getChecker, isGlobal, onFallback) {
  let accepted;
  return (node) => {
    if (accepted) return accepted.has(node);
    accepted = new WeakSet();
    const names = new Map(),
      refs = [],
      events = [];
    function scan(n) {
      if (ts.isIdentifier(n)) {
        if (!names.has(n.text)) names.set(n.text, []);
        names.get(n.text).push(n);
      } else if (ts.isJsxAttribute(n) && n.name.getText() === 'ref') {
        const id = n.initializer?.expression;
        if (id && ts.isIdentifier(id)) refs.push(id);
      } else if (
        ts.isCallExpression(n) &&
        ts.isPropertyAccessExpression(n.expression) &&
        ['getBoundingClientRect', 'setPointerCapture'].includes(n.expression.name.text)
      ) {
        events.push(n);
      }
      ts.forEachChild(n, scan);
    }
    scan(src);
    const checker = getChecker();
    function uses(name) {
      const symbol = checker.getSymbolAtLocation(name);
      return names
        .get(name.text)
        .filter(
          (id) =>
            id !== name &&
            (ts.isShorthandPropertyAssignment(id.parent)
              ? checker.getShorthandAssignmentValueSymbol(id.parent)
              : checker.getSymbolAtLocation(id)) === symbol,
        );
    }
    function coordinate(expr) {
      const p = expr.parent;
      return (
        ts.isPropertyAccessExpression(p) &&
        p.expression === expr &&
        coordinates.has(p.name.text) &&
        !ts.isAssignmentTarget(p) &&
        !ts.isDeleteExpression(p.parent)
      );
    }
    function rect(call) {
      if (call.arguments.length) return false;
      if (coordinate(call)) return true;
      const name = binding(call);
      if (!name) return false;
      const reads = uses(name);
      return reads.length && reads.every(coordinate);
    }
    for (const id of refs) {
      const decl = checker.getSymbolAtLocation(id)?.declarations;
      if (decl?.length !== 1 || !ts.isVariableDeclaration(decl[0]) || !ts.isIdentifier(decl[0].name))
        continue;
      const proved = measuredRef(decl[0].name, checker, uses, isGlobal, rect);
      if (!proved) continue;
      for (const n of proved.nodes) accepted.add(n);
      if (onFallback) for (const { guard, exit } of proved.fallbacks) onFallback(guard, exit);
    }
    for (const call of events) {
      if (eventMethod(call, checker, uses, rect)) accepted.add(call.expression.name);
    }
    return accepted.has(node);
  };
}
