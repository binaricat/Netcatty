import ts from 'typescript';

export function sourceBindings(src) {
  const file = src.fileName;
  // Resolve lexical bindings only in the already-loaded file. Never follow
  // imports into the host or read libraries while inspecting author code.
  let checker;
  function getChecker() {
    checker ??= ts
      .createProgram(
        [file],
        { allowJs: true, noLib: true, noResolve: true },
        {
          getSourceFile: (name) => (name === file ? src : undefined),
          getDefaultLibFileName: () => '',
          getCurrentDirectory: () => '',
          getCanonicalFileName: (name) => name,
          useCaseSensitiveFileNames: () => true,
          getNewLine: () => '\n',
          fileExists: (name) => name === file,
          readFile: () => undefined,
          writeFile() {},
        },
      )
      .getTypeChecker();
    return checker;
  }
  function isGlobal(node) {
    const parent = node.parent;
    if (ts.isPropertyAccessExpression(parent) && parent.name === node) return false;
    const checker = getChecker();
    return !(ts.isShorthandPropertyAssignment(parent)
      ? checker.getShorthandAssignmentValueSymbol(parent)
      : checker.getSymbolAtLocation(node));
  }
  return { getChecker, isGlobal };
}
