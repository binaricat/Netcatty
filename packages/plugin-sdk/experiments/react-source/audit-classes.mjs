// Build time only. Defer element-specific CSS decisions until the JSX
// visitor has seen all files. Never execute the author's expressions.
import ts from 'typescript';

function binding(node, checker) {
  if (!ts.isIdentifier(node)) return;
  const declarations = checker().getSymbolAtLocation(node)?.declarations;
  if (declarations?.length === 1) return declarations[0];
}

// Enumerate small closed sets of strings. A template interpolation can
// introduce whitespace and *another* class, even after a fixed prefix.
function strings(expr, checker, defaults, helpers) {
  let budget = 128;
  const join = (a, b) => (a && b && a.length + b.length <= 32 ? a.concat(b) : undefined);
  function alternatives(node) {
    if (!node || --budget < 0) return;
    if (ts.isStringLiteralLike(node)) return node.text.length <= 4096 ? [node.text] : undefined;
    if (ts.isParenthesizedExpression(node)) return alternatives(node.expression);
    if (ts.isConditionalExpression(node))
      return join(alternatives(node.whenTrue), alternatives(node.whenFalse));
    if (ts.isTemplateExpression(node)) {
      let parts = [node.head.text];
      for (const span of node.templateSpans) {
        const choices = alternatives(span.expression);
        if (!choices || parts.length * choices.length > 32) return;
        parts = parts.flatMap((prefix) => choices.map((s) => prefix + s + span.literal.text));
        if (parts.some((s) => s.length > 4096)) return;
      }
      return parts;
    }
    if (ts.isIdentifier(node)) {
      const decl = binding(node, checker);
      if (decl && ts.isVariableDeclaration(decl) && decl.parent.flags & ts.NodeFlags.Const)
        return alternatives(decl.initializer);
      if (
        decl &&
        ts.isBindingElement(decl) &&
        decl.initializer &&
        !decl.propertyName &&
        node.text === 'className' &&
        ts.isObjectBindingPattern(decl.parent) &&
        ts.isParameter(decl.parent.parent) &&
        ts.isFunctionDeclaration(decl.parent.parent.parent)
      ) {
        const owner = decl.parent.parent.parent;
        if (
          !owner.name ||
          owner.parameters.length !== 1 ||
          owner.parameters[0].initializer ||
          owner.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword) ||
          !/^[A-Z]/.test(owner.name.text)
        )
          return;
        defaults.add(owner.name.text);
        return alternatives(decl.initializer);
      }
    }
    if (ts.isCallExpression(node)) {
      const fn = binding(node.expression, checker);
      if (
        fn &&
        ts.isFunctionDeclaration(fn) &&
        fn.body &&
        !fn.asteriskToken &&
        !fn.modifiers?.some((m) => m.kind === ts.SyntaxKind.AsyncKeyword) &&
        ts.isReturnStatement(fn.body.statements.at(-1) ?? fn.body)
      ) {
        helpers.add(node.expression.text);
        return returns(fn.body);
      }
    }
  }
  // Only simple local helpers that return known strings on every path.
  function returns(stmt) {
    if (--budget < 0) return;
    if (ts.isReturnStatement(stmt)) return alternatives(stmt.expression);
    if (ts.isIfStatement(stmt))
      return join(returns(stmt.thenStatement), stmt.elseStatement ? returns(stmt.elseStatement) : []);
    if (ts.isBlock(stmt)) {
      let result = [];
      for (const child of stmt.statements) {
        result = join(result, returns(child));
        if (!result) return;
      }
      return result;
    }
  }
  return alternatives(expr);
}

export function classUsage() {
  const deferred = [],
    classes = new Map(),
    observed = new Map(),
    defaults = new Set(),
    components = new Set(),
    escaped = new Set();
  const helpers = new Set(),
    assigned = new Set();
  let uncertain = false;
  let intrinsicSpread = false;
  return {
    get pending() {
      return deferred.length > 0;
    },
    defer(verify) {
      deferred.push(verify);
    },
    inspect(node, checker) {
      if (ts.isIdentifier(node)) {
        if (ts.isAssignmentTarget(node)) assigned.add(node.text);
        if (/^(?:createElement|cloneElement|jsx|jsxs)$/.test(node.text)) {
          uncertain = true;
          intrinsicSpread = true;
        }
        if (
          /^[A-Z]/.test(node.text) &&
          !ts.isFunctionDeclaration(node.parent) &&
          !ts.isJsxOpeningElement(node.parent) &&
          !ts.isJsxSelfClosingElement(node.parent) &&
          !ts.isJsxClosingElement(node.parent) &&
          !(ts.isImportSpecifier(node.parent) && !node.parent.propertyName)
        )
          escaped.add(node.text);
        return;
      }
      if (!ts.isJsxOpeningElement(node) && !ts.isJsxSelfClosingElement(node)) return;
      const tag = node.tagName.getText();
      const intrinsic = /^[a-z][a-z0-9-]*$/.test(tag);
      if (!intrinsic) components.add(tag);
      for (const attr of node.attributes.properties) {
        if (ts.isJsxSpreadAttribute(attr)) {
          uncertain = true;
          if (intrinsic) intrinsicSpread = true;
          return;
        }
        if (attr.name.getText() !== 'className') continue;
        const value = attr.initializer;
        const expr = value && ts.isJsxExpression(value) ? value.expression : value;
        if (!intrinsic) escaped.add(tag);
        const values = strings(expr, checker, defaults, helpers);
        // React decodes JSX entities in quoted attributes after parsing.
        if (!values || (ts.isStringLiteral(value) && value.text.includes('&'))) {
          uncertain = true;
          // Still record any static tokens from an unresolved template literal
          // so a non-matching tag cannot hide a class from observed tag evidence.
          if (expr && ts.isTemplateExpression(expr)) {
            const chunks = [expr.head.text, ...expr.templateSpans.map((s) => s.literal.text)];
            for (const chunk of chunks) {
              for (const name of chunk.split(/\s+/)) {
                if (!name) continue;
                const next = !intrinsic || (observed.has(name) && observed.get(name) !== tag) ? null : tag;
                observed.set(name, next);
              }
            }
          }
          return;
        }
        for (const text of values) {
          for (const name of text.split(/\s+/)) {
            if (!name) continue;
            const next = !intrinsic || (observed.has(name) && observed.get(name) !== tag) ? null : tag;
            observed.set(name, next);
            if (!uncertain) {
              classes.set(name, !intrinsic || (classes.has(name) && classes.get(name) !== tag) ? null : tag);
            }
          }
        }
      }
    },
    finish() {
      // A destructured className default is sufficient only if every source
      // invocation omits className, with no spread or escaped component.
      for (const name of defaults) if (!components.has(name) || escaped.has(name)) uncertain = true;
      if (defaults.size && assigned.has('className')) uncertain = true;
      for (const name of helpers) if (assigned.has(name)) uncertain = true;
      for (const verify of deferred) verify(uncertain ? undefined : classes, intrinsicSpread ? undefined : observed);
      deferred.length = 0;
      for (const index of [classes, observed, defaults, components, escaped, helpers, assigned]) index.clear();
    },
  };
}
