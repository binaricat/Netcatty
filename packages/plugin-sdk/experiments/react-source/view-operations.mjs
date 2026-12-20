// Build-time only. Follow the public SDK's cancellable Promise signatures so
// the guest doesn't need a separate list of methods or host-specific rules.
import ts from 'typescript';

export function viewOperations(source) {
  const file = ts.createSourceFile('index.ts', source, ts.ScriptTarget.Latest);
  const interfaces = new Map(file.statements.filter(ts.isInterfaceDeclaration).map((n) => [n.name.text, n]));
  const ref = (t) => t && ts.isTypeReferenceNode(t) && ts.isIdentifier(t.typeName) && t.typeName.text;
  function visit(name, parents = []) {
    if (!interfaces.has(name) || parents.includes(name)) return;
    const entries = [];
    for (const member of interfaces.get(name).members) {
      if (!member.name || !ts.isIdentifier(member.name)) continue;
      const type = ref(member.type);
      if (ts.isPropertySignature(member)) {
        const nested = visit(type, [...parents, name]);
        if (nested) entries.push([member.name.text, nested]);
      } else if (
        ts.isMethodSignature(member) &&
        type === 'Promise' &&
        member.parameters.some((p) => ref(p.type) === 'CancellationToken')
      ) {
        entries.push([member.name.text, true]);
      }
    }
    return entries.length ? Object.fromEntries(entries) : undefined;
  }
  const operations = visit('PluginContext');
  if (!operations) throw new Error('SDK declares no cancellable plugin operations');
  return operations;
}
